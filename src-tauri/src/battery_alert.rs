use crate::hid_manager::FullMouseState;
use crate::i18n::Locale;

pub const LOW_BATTERY_THRESHOLD: u8 = 20;
pub const LOW_BATTERY_RESET_THRESHOLD: u8 = 25;
pub const CRITICAL_BATTERY_THRESHOLD: u8 = 10;
pub const CRITICAL_BATTERY_RESET_THRESHOLD: u8 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryAlertKind {
    Low(u8),
    Critical(u8),
}

#[derive(Debug, Default)]
pub struct BatteryAlertTracker {
    low_notified: bool,
    critical_notified: bool,
}

impl BatteryAlertTracker {
    pub fn evaluate(&mut self, state: &FullMouseState) -> Option<BatteryAlertKind> {
        if !state.connected || state.demo_mode {
            return None;
        }
        let level = state.battery.battery_value;
        let charging = state.battery.charge_flag == 1;

        // Ignore unreadable 0% readings or charging state (reset hysteresis when charging)
        if charging {
            self.low_notified = false;
            self.critical_notified = false;
            return None;
        }
        if level == 0 {
            return None;
        }

        if level >= LOW_BATTERY_RESET_THRESHOLD {
            self.low_notified = false;
            self.critical_notified = false;
            return None;
        }
        if level >= CRITICAL_BATTERY_RESET_THRESHOLD {
            self.critical_notified = false;
        }

        if level <= CRITICAL_BATTERY_THRESHOLD && !self.critical_notified {
            self.critical_notified = true;
            self.low_notified = true;
            return Some(BatteryAlertKind::Critical(level));
        }

        if level <= LOW_BATTERY_THRESHOLD && !self.low_notified {
            self.low_notified = true;
            return Some(BatteryAlertKind::Low(level));
        }

        None
    }
}

pub fn format_battery_alert(kind: BatteryAlertKind, locale: Locale) -> (String, String) {
    match (kind, locale) {
        (BatteryAlertKind::Low(pct), Locale::Pt) => (
            "K-Snake X11 - Bateria Fraca".to_string(),
            format!(
                "A bateria do mouse está em {}%. Conecte o cabo USB em breve para carregar.",
                pct
            ),
        ),
        (BatteryAlertKind::Critical(pct), Locale::Pt) => (
            "K-Snake X11 - Bateria Crítica".to_string(),
            format!(
                "A bateria do mouse está em {}%! Conecte o cabo USB agora para evitar desligamento.",
                pct
            ),
        ),
        (BatteryAlertKind::Low(pct), Locale::En) => (
            "K-Snake X11 - Low Battery".to_string(),
            format!(
                "Mouse battery is at {}%. Connect the USB cable soon to recharge.",
                pct
            ),
        ),
        (BatteryAlertKind::Critical(pct), Locale::En) => (
            "K-Snake X11 - Critical Battery".to_string(),
            format!(
                "Mouse battery is at {}%! Connect the USB cable now to prevent shutdown.",
                pct
            ),
        ),
    }
}

#[cfg(all(target_os = "windows", not(test)))]
pub fn send_windows_notification(title: &str, body: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::time::Duration;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        h_wnd: *mut std::ffi::c_void,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: *mut std::ffi::c_void,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: Guid,
        h_balloon_icon: *mut std::ffi::c_void,
    }

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: *mut std::ffi::c_void,
            h_menu: *mut std::ffi::c_void,
            h_instance: *mut std::ffi::c_void,
            lp_param: *mut std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
        fn DestroyWindow(h_wnd: *mut std::ffi::c_void) -> i32;
        fn LoadIconW(
            h_instance: *mut std::ffi::c_void,
            lp_icon_name: *const u16,
        ) -> *mut std::ffi::c_void;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> i32;
    }

    const HWND_MESSAGE: isize = -3;
    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_DELETE: u32 = 0x0000_0002;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;
    const NIF_INFO: u32 = 0x0000_0010;
    const NIIF_WARNING: u32 = 0x0000_0002;
    const IDI_WARNING: usize = 32515;

    fn copy_wide_trunc<const N: usize>(src: &str, dst: &mut [u16; N]) {
        let mut idx = 0usize;
        for u in OsStr::new(src).encode_wide() {
            if idx + 1 >= N {
                break;
            }
            dst[idx] = u;
            idx += 1;
        }
        dst[idx] = 0;
    }

    let title_owned = title.to_string();
    let body_owned = body.to_string();

    std::thread::spawn(move || {
        let class_name: Vec<u16> = OsStr::new("STATIC").encode_wide().chain(Some(0)).collect();
        let win_name: Vec<u16> = OsStr::new("KSnakeX11Notify")
            .encode_wide()
            .chain(Some(0))
            .collect();

        // SAFETY: Standard Win32 message-only window + Shell_NotifyIconW balloon toast notification.
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                win_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE as *mut std::ffi::c_void,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if hwnd.is_null() {
                return;
            }

            let h_icon = LoadIconW(std::ptr::null_mut(), IDI_WARNING as *const u16);

            let mut nid: NotifyIconDataW = std::mem::zeroed();
            nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
            nid.h_wnd = hwnd;
            nid.u_id = 0x5811;
            nid.u_flags = NIF_ICON | NIF_TIP | NIF_INFO;
            nid.h_icon = h_icon;
            nid.dw_info_flags = NIIF_WARNING;
            nid.u_timeout_or_version = 10_000;

            copy_wide_trunc("K-Snake X11 Control Center", &mut nid.sz_tip);
            copy_wide_trunc(&title_owned, &mut nid.sz_info_title);
            copy_wide_trunc(&body_owned, &mut nid.sz_info);

            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                // Keep icon briefly so Windows Shell hands the toast cleanly to Action Center
                std::thread::sleep(Duration::from_secs(6));
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            let _ = DestroyWindow(hwnd);
        }
    });
}

#[cfg(any(not(target_os = "windows"), test))]
pub fn send_windows_notification(_title: &str, _body: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{default_buttons, BatteryInfo, MouseConfig};
    use crate::smart_sync::SmartSyncStatus;

    fn make_state(connected: bool, demo: bool, battery: u8, charging: u8) -> FullMouseState {
        FullMouseState {
            connected,
            demo_mode: demo,
            connect_mode: "2.4G".to_string(),
            online: connected,
            firmware_version: "2.1.7".to_string(),
            battery: BatteryInfo {
                battery_value: battery,
                charge_flag: charging,
            },
            config: MouseConfig::default(),
            buttons: default_buttons(),
            smart_sync: SmartSyncStatus::default(),
        }
    }

    #[test]
    fn test_battery_alert_thresholds_hysteresis_and_charging_reset() {
        let mut tracker = BatteryAlertTracker::default();

        // Disconnected, demo, 0%, and normal >20% never alert
        assert_eq!(tracker.evaluate(&make_state(false, false, 15, 0)), None);
        assert_eq!(tracker.evaluate(&make_state(true, true, 15, 0)), None);
        assert_eq!(tracker.evaluate(&make_state(true, false, 0, 0)), None);
        assert_eq!(tracker.evaluate(&make_state(true, false, 50, 0)), None);

        // Drop to 20% -> triggers Low once
        assert_eq!(
            tracker.evaluate(&make_state(true, false, 20, 0)),
            Some(BatteryAlertKind::Low(20))
        );
        // Repeated 19% or bounce to 22% -> suppressed by hysteresis (no spam)
        assert_eq!(tracker.evaluate(&make_state(true, false, 19, 0)), None);
        assert_eq!(tracker.evaluate(&make_state(true, false, 22, 0)), None);
        assert_eq!(tracker.evaluate(&make_state(true, false, 18, 0)), None);

        // Drop to 10% -> triggers Critical once
        assert_eq!(
            tracker.evaluate(&make_state(true, false, 10, 0)),
            Some(BatteryAlertKind::Critical(10))
        );
        assert_eq!(tracker.evaluate(&make_state(true, false, 8, 0)), None);

        // Plugging in USB charger resets both thresholds
        assert_eq!(tracker.evaluate(&make_state(true, false, 10, 1)), None);
        // Unplugging at 18% triggers Low again
        assert_eq!(
            tracker.evaluate(&make_state(true, false, 18, 0)),
            Some(BatteryAlertKind::Low(18))
        );
    }
}
