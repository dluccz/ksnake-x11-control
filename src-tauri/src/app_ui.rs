use crate::app_icon;
use crate::backup::{BackupStore, MouseBackupEntry};
use crate::battery_alert::{format_battery_alert, send_windows_notification, BatteryAlertTracker};
use crate::hid_manager::{FullMouseState, HidConnectionManager};
use crate::i18n::{
    format_drift_fields, light_mode_label, short_btn_label, smart_health_label,
    translate_action_name, Locale,
};
use crate::key_catalog::{
    hid_code_to_keyboard_index, slint_key_text_to_hid, KEYBOARD_HID_KEYS, MEDIA_ACTIONS,
    MOUSE_ACTIONS, REPORT_RATE_HZ,
};
use crate::protocol::{
    ButtonAssignment, MouseConfig, SENSOR_FLAG_LINEAR_CORRECTION, SENSOR_FLAG_MOTION_SYNC,
    SENSOR_FLAG_RIPPLE_CONTROL,
};
use crate::smart_sync::{SmartStateStore, SmartSyncHealth};
use crate::win_window;
use slint::{
    CloseRequestResponse, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode,
    VecModel, Weak,
};
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

slint::include_modules!();

const APP_IDENTIFIER: &str = "com.ksnake.x11.control";
const WINDOW_TITLE: &str = "K-Snake X11 Control Center";

thread_local! {
    static UI_DRAIN_CB: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

#[derive(Clone)]
struct UiDispatcher {
    tx: std::sync::mpsc::Sender<UiSignal>,
}

impl UiDispatcher {
    fn send(&self, sig: UiSignal) {
        if self.tx.send(sig).is_ok() {
            let _ = slint::invoke_from_event_loop(|| {
                UI_DRAIN_CB.with(|cell| {
                    if let Some(cb) = cell.borrow_mut().as_mut() {
                        cb();
                    }
                });
            });
        }
    }
}

fn sync_vec_model<T: Clone + PartialEq + 'static>(model: &VecModel<T>, next: &[T]) {
    if model.row_count() == next.len() {
        for (i, item) in next.iter().enumerate() {
            if model.row_data(i).as_ref() != Some(item) {
                model.set_row_data(i, item.clone());
            }
        }
    } else {
        model.set_vec(next.to_vec());
    }
}

fn resolve_app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join(APP_IDENTIFIER);
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join(APP_IDENTIFIER);
    }
    PathBuf::from(".")
}

fn load_locale(data_dir: &PathBuf) -> Locale {
    let p = data_dir.join("ksnake_x11_locale.txt");
    match fs::read_to_string(p) {
        Ok(raw) => Locale::from_str(raw.trim()),
        Err(_) => Locale::Pt,
    }
}

fn save_locale(data_dir: &PathBuf, locale: Locale) {
    let _ = fs::create_dir_all(data_dir);
    let _ = fs::write(data_dir.join("ksnake_x11_locale.txt"), locale.as_str());
}

#[cfg(target_os = "windows")]
fn local_tz_offset_secs() -> i64 {
    #[repr(C)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    #[repr(C)]
    struct TimeZoneInfo {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTimeWin,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTimeWin,
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(lp: *mut TimeZoneInfo) -> u32;
    }
    let mut tzi: TimeZoneInfo = unsafe { std::mem::zeroed() };
    let mode = unsafe { GetTimeZoneInformation(&mut tzi) };
    let mut bias_mins = tzi.bias;
    if mode == 2 {
        bias_mins += tzi.daylight_bias;
    } else if mode == 1 {
        bias_mins += tzi.standard_bias;
    }
    -(bias_mins as i64) * 60
}

#[cfg(not(target_os = "windows"))]
fn local_tz_offset_secs() -> i64 {
    0
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

fn format_timestamp(ms: Option<u64>, locale: Locale) -> String {
    let Some(ms) = ms else {
        return match locale {
            Locale::Pt => "Ainda não".to_string(),
            Locale::En => "Not yet".to_string(),
        };
    };
    let tz = local_tz_offset_secs();
    let local_secs = (ms / 1000) as i64 + tz;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + tz;

    let days = local_secs.div_euclid(86_400);
    let now_days = now_secs.div_euclid(86_400);
    let sod = local_secs.rem_euclid(86_400);
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;

    if days == now_days {
        format!("{:02}:{:02}:{:02}", hh, mm, ss)
    } else {
        let (_y, m, d) = civil_from_days(days);
        format!("{:02}/{:02} {:02}:{:02}", d, m, hh, mm)
    }
}

struct UiController {
    locale: Locale,
    state: FullMouseState,
    backups: Vec<MouseBackupEntry>,
    last_auto_sync_count: u32,
    last_sync_ts: Option<u64>,
    window_visible: bool,
    toast_timer: Timer,
    tray: Option<TrayIcon>,
    last_tray_visible: Option<bool>,
    last_tray_tooltip: Option<&'static str>,
    battery_alert: BatteryAlertTracker,
    dpi_stages_model: Rc<VecModel<DpiStageItem>>,
    button_pin_labels_model: Rc<VecModel<SharedString>>,
    mouse_actions_model: Rc<VecModel<ActionChipItem>>,
    media_actions_model: Rc<VecModel<ActionChipItem>>,
    keyboard_keys_model: Rc<VecModel<KeyOptionItem>>,
    backups_model: Rc<VecModel<BackupItem>>,
}

impl UiController {
    fn sync_tray_state(&mut self, manager: &HidConnectionManager) {
        if let Some(ref tray) = self.tray {
            let show = manager.should_show_tray_icon() || !self.window_visible;
            if self.last_tray_visible != Some(show) {
                let _ = tray.set_visible(show);
                self.last_tray_visible = Some(show);
            }
            let tooltip = if manager.is_smart_mode_enabled() {
                "K-Snake X11 Control Center - Modo Inteligente Ativo"
            } else {
                "K-Snake X11 Control Center"
            };
            if self.last_tray_tooltip != Some(tooltip) {
                let _ = tray.set_tooltip(Some(tooltip));
                self.last_tray_tooltip = Some(tooltip);
            }
        }
    }

    fn show_toast(&self, ui: &MainWindow, text: String, is_error: bool) {
        ui.set_toast_text(SharedString::from(text));
        ui.set_toast_error(is_error);
        ui.set_toast_visible(true);
        let ui_weak = ui.as_weak();
        self.toast_timer
            .start(TimerMode::SingleShot, Duration::from_millis(3000), move || {
                if let Some(w) = ui_weak.upgrade() {
                    w.set_toast_visible(false);
                }
            });
    }

    fn refresh_button_models(&self, ui: &MainWindow) {
        let locale = self.locale;
        let sel_idx = (ui.get_selected_btn_index().max(0) as usize).min(5);
        let selected_btn = self.state.buttons.get(sel_idx);
        let selected_name = selected_btn.map(|b| b.name.as_str()).unwrap_or("");

        let header = match locale {
            Locale::Pt => format!("Botão {} • {}", sel_idx + 1, short_btn_label(locale, sel_idx)),
            Locale::En => format!("Button {} • {}", sel_idx + 1, short_btn_label(locale, sel_idx)),
        };
        ui.set_selected_button_header(SharedString::from(header));

        let pin_labels: Vec<SharedString> = (0..6)
            .map(|i| {
                let raw = self
                    .state
                    .buttons
                    .get(i)
                    .map(|b| b.name.as_str())
                    .unwrap_or_else(|| short_btn_label(locale, i));
                SharedString::from(translate_action_name(locale, raw))
            })
            .collect();
        sync_vec_model(&self.button_pin_labels_model, &pin_labels);

        let mouse_items: Vec<ActionChipItem> = MOUSE_ACTIONS
            .iter()
            .map(|act| ActionChipItem {
                name: SharedString::from(act.name),
                label: SharedString::from(translate_action_name(locale, act.name)),
                active: selected_name == act.name,
            })
            .collect();
        sync_vec_model(&self.mouse_actions_model, &mouse_items);

        let media_items: Vec<ActionChipItem> = MEDIA_ACTIONS
            .iter()
            .map(|act| ActionChipItem {
                name: SharedString::from(act.name),
                label: SharedString::from(translate_action_name(locale, act.name)),
                active: selected_name == act.name,
            })
            .collect();
        sync_vec_model(&self.media_actions_model, &media_items);

        let cur_hid = ui.get_selected_hid_key() as u8;
        let key_items: Vec<KeyOptionItem> = KEYBOARD_HID_KEYS
            .iter()
            .map(|k| KeyOptionItem {
                label: SharedString::from(k.label),
                hid_code: k.hid_code as i32,
                selected: k.hid_code == cur_hid,
            })
            .collect();
        sync_vec_model(&self.keyboard_keys_model, &key_items);
        let sel_label = KEYBOARD_HID_KEYS
            .get(hid_code_to_keyboard_index(cur_hid))
            .map(|k| k.label)
            .unwrap_or("A");
        ui.set_selected_hid_key_label(SharedString::from(sel_label));
    }

    fn sync_selected_button_editor(&self, ui: &MainWindow, idx: usize) {
        if let Some(btn) = self.state.buttons.get(idx) {
            if btn.r#type == 16 || btn.r#type == 64 {
                ui.set_key_assign_tab(SharedString::from("keyboard"));
                let mods = btn.code1;
                ui.set_mod_ctrl((mods & 1) != 0 || ((mods >> 4) & 1) != 0);
                ui.set_mod_shift(((mods >> 1) & 1) != 0 || ((mods >> 5) & 1) != 0);
                ui.set_mod_alt(((mods >> 2) & 1) != 0 || ((mods >> 6) & 1) != 0);
                ui.set_mod_win(((mods >> 3) & 1) != 0 || ((mods >> 7) & 1) != 0);
                if btn.code2 != 0 {
                    ui.set_selected_hid_key(btn.code2 as i32);
                }
            } else if btn.r#type == 48 {
                ui.set_key_assign_tab(SharedString::from("media"));
            } else {
                ui.set_key_assign_tab(SharedString::from("mouse"));
            }
        }
        self.refresh_button_models(ui);
    }

    fn refresh_backups_model(&self, _ui: &MainWindow) {
        let items: Vec<BackupItem> = self
            .backups
            .iter()
            .map(|b| {
                let hz = REPORT_RATE_HZ
                    .get(b.config.report_rate as usize)
                    .copied()
                    .unwrap_or(1000);
                let summary = format!(
                    "{}/{}/{} DPI • {} Hz • LOD {}mm",
                    b.config.dpi1_value,
                    b.config.dpi2_value,
                    b.config.dpi3_value,
                    hz,
                    b.config.lod_value
                );
                BackupItem {
                    id: SharedString::from(b.id.as_str()),
                    name: SharedString::from(b.name.as_str()),
                    summary: SharedString::from(summary),
                }
            })
            .collect();
        sync_vec_model(&self.backups_model, &items);
    }

    fn apply_state_to_ui(&mut self, ui: &MainWindow, st: FullMouseState, update_controls: bool) {
        self.state = st.clone();
        let locale = self.locale;
        let cfg = &st.config;
        let smart = &st.smart_sync;

        ui.set_locale(SharedString::from(locale.as_str()));
        ui.set_connected(st.connected);
        ui.set_demo_mode(st.demo_mode);
        ui.set_connect_mode(SharedString::from(st.connect_mode.as_str()));
        ui.set_firmware_version(SharedString::from(st.firmware_version.as_str()));
        ui.set_battery_value(st.battery.battery_value as i32);
        ui.set_battery_charging(st.battery.charge_flag == 1);

        let dev_dot = if st.demo_mode || !st.connected {
            "warn"
        } else {
            "ok"
        };
        ui.set_device_dot_mode(SharedString::from(dev_dot));

        let dev_status = if st.demo_mode {
            match locale {
                Locale::Pt => "Simulação",
                Locale::En => "Simulation",
            }
        } else if st.connected {
            match locale {
                Locale::Pt => "Conectado",
                Locale::En => "Connected",
            }
        } else {
            match locale {
                Locale::Pt => "Aguardando Mouse",
                Locale::En => "Waiting for Mouse",
            }
        };
        ui.set_device_status_label(SharedString::from(dev_status));

        // Smart Sync telemetry
        ui.set_smart_enabled(smart.enabled);
        ui.set_smart_minimize_tray(smart.minimize_to_tray);
        ui.set_smart_autostart(smart.start_with_windows);
        ui.set_smart_has_cache(smart.has_cache);
        ui.set_smart_health_label(SharedString::from(smart_health_label(locale, smart.health)));

        let (smart_dot, smart_tone) = if !smart.enabled {
            ("off", "smart-off")
        } else if matches!(
            smart.health,
            SmartSyncHealth::Synced | SmartSyncHealth::RestoredFromCache
        ) {
            ("ok", "smart-ok")
        } else {
            ("warn", "smart-warn")
        };
        ui.set_smart_dot_mode(SharedString::from(smart_dot));
        ui.set_smart_pill_tone(SharedString::from(smart_tone));
        ui.set_smart_cache_updated(SharedString::from(format_timestamp(
            smart.cache_updated_at_ms,
            locale,
        )));
        ui.set_smart_last_sync(SharedString::from(format_timestamp(
            smart.last_synced_at_ms,
            locale,
        )));
        ui.set_smart_auto_restores(smart.auto_sync_count as i32);
        ui.set_smart_last_drift(SharedString::from(format_drift_fields(
            locale,
            &smart.last_drift_fields,
        )));

        if update_controls {
            let hz = REPORT_RATE_HZ
                .get(cfg.report_rate as usize)
                .copied()
                .unwrap_or(1000);
            ui.set_current_hz(hz as i32);
            let interval_str = match (locale, hz) {
                (Locale::Pt, 1000) => "Intervalo de 1 ms",
                (Locale::Pt, 500) => "Intervalo de 2 ms",
                (Locale::Pt, 250) => "Intervalo de 4 ms",
                (Locale::Pt, 125) => "Intervalo de 8 ms",
                (Locale::En, 1000) => "1 ms interval",
                (Locale::En, 500) => "2 ms interval",
                (Locale::En, 250) => "4 ms interval",
                (Locale::En, 125) => "8 ms interval",
                _ => "1 ms",
            };
            ui.set_current_interval_text(SharedString::from(interval_str));

            let dpis = [
                cfg.dpi1_value,
                cfg.dpi2_value,
                cfg.dpi3_value,
                cfg.dpi4_value,
                cfg.dpi5_value,
                cfg.dpi6_value,
            ];
            let count = cfg.dpi_count.clamp(1, 6);
            let active_idx = (cfg.dpi_index as usize).min((count - 1) as usize);
            ui.set_dpi_count(count as i32);
            ui.set_active_dpi_stage((active_idx + 1) as i32);
            ui.set_current_dpi(dpis[active_idx] as i32);
            ui.set_report_rate(cfg.report_rate as i32);
            ui.set_lod_value(cfg.lod_value as i32);
            ui.set_key_respond(cfg.key_respond as i32);
            ui.set_scroll_flag(cfg.scroll_flag as i32);
            ui.set_light_mode(cfg.light_mode as i32);
            ui.set_sleep_light(cfg.sleep_light as i32);
            ui.set_motion_sync((cfg.sensor_flag & SENSOR_FLAG_MOTION_SYNC) != 0);
            ui.set_ripple_control((cfg.sensor_flag & SENSOR_FLAG_RIPPLE_CONTROL) != 0);
            ui.set_angle_snapping((cfg.sensor_flag & SENSOR_FLAG_LINEAR_CORRECTION) != 0);
            ui.set_move_light_off(cfg.move_light_flag == 1);
            ui.set_wake_on_move(cfg.wakeup_flag == 1);

            let stage_models: Vec<DpiStageItem> = dpis
                .iter()
                .enumerate()
                .map(|(i, &val)| DpiStageItem {
                    value: val as i32,
                    enabled: i < count as usize,
                    active: i == active_idx,
                })
                .collect();
            sync_vec_model(&self.dpi_stages_model, &stage_models);

            self.refresh_button_models(ui);
        }

        self.last_auto_sync_count = smart.auto_sync_count;
        self.last_sync_ts = smart.last_synced_at_ms;
    }
    fn apply_telemetry_only(&mut self, ui: &MainWindow, st: &FullMouseState) {
        self.state.connected = st.connected;
        self.state.demo_mode = st.demo_mode;
        self.state.connect_mode = st.connect_mode.clone();
        self.state.firmware_version = st.firmware_version.clone();
        self.state.battery = st.battery.clone();
        self.state.smart_sync = st.smart_sync.clone();

        let locale = self.locale;
        let smart = &st.smart_sync;

        ui.set_connected(st.connected);
        ui.set_demo_mode(st.demo_mode);
        ui.set_connect_mode(SharedString::from(st.connect_mode.as_str()));
        ui.set_firmware_version(SharedString::from(st.firmware_version.as_str()));
        ui.set_battery_value(st.battery.battery_value as i32);
        ui.set_battery_charging(st.battery.charge_flag == 1);

        let dev_dot = if st.demo_mode || !st.connected {
            "warn"
        } else {
            "ok"
        };
        ui.set_device_dot_mode(SharedString::from(dev_dot));

        let dev_status = if st.demo_mode {
            match locale {
                Locale::Pt => "Simulação",
                Locale::En => "Simulation",
            }
        } else if st.connected {
            match locale {
                Locale::Pt => "Conectado",
                Locale::En => "Connected",
            }
        } else {
            match locale {
                Locale::Pt => "Aguardando Mouse",
                Locale::En => "Waiting for Mouse",
            }
        };
        ui.set_device_status_label(SharedString::from(dev_status));

        ui.set_smart_enabled(smart.enabled);
        ui.set_smart_minimize_tray(smart.minimize_to_tray);
        ui.set_smart_autostart(smart.start_with_windows);
        ui.set_smart_has_cache(smart.has_cache);
        ui.set_smart_health_label(SharedString::from(smart_health_label(locale, smart.health)));

        let (smart_dot, smart_tone) = if !smart.enabled {
            ("off", "smart-off")
        } else if matches!(
            smart.health,
            SmartSyncHealth::Synced | SmartSyncHealth::RestoredFromCache
        ) {
            ("ok", "smart-ok")
        } else {
            ("warn", "smart-warn")
        };
        ui.set_smart_dot_mode(SharedString::from(smart_dot));
        ui.set_smart_pill_tone(SharedString::from(smart_tone));
        ui.set_smart_cache_updated(SharedString::from(format_timestamp(
            smart.cache_updated_at_ms,
            locale,
        )));
        ui.set_smart_last_sync(SharedString::from(format_timestamp(
            smart.last_synced_at_ms,
            locale,
        )));
        ui.set_smart_auto_restores(smart.auto_sync_count as i32);
        ui.set_smart_last_drift(SharedString::from(format_drift_fields(
            locale,
            &smart.last_drift_fields,
        )));

        self.last_auto_sync_count = smart.auto_sync_count;
        self.last_sync_ts = smart.last_synced_at_ms;
    }
}

fn spawn_config_commit(
    manager: Arc<HidConnectionManager>,
    ui_weak: Weak<MainWindow>,
    ctrl: Rc<RefCell<UiController>>,
    tx: UiDispatcher,
    next_cfg: MouseConfig,
    debounce_seq: Arc<AtomicU64>,
    pending_cfg: Arc<Mutex<Option<MouseConfig>>>,
    immediate: bool,
) {
    // Update UI optimistically first so sliders feel instant (0ms lag)
    if let Some(ui) = ui_weak.upgrade() {
        let mut st_opt = ctrl.borrow().state.clone();
        st_opt.config = next_cfg.clone();
        ctrl.borrow_mut().apply_state_to_ui(&ui, st_opt, true);
    }

    let seq = debounce_seq.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut guard) = pending_cfg.lock() {
        *guard = Some(next_cfg);
    }

    std::thread::spawn(move || {
        if !immediate {
            std::thread::sleep(Duration::from_millis(85));
            if debounce_seq.load(Ordering::SeqCst) != seq {
                return;
            }
        }
        let cfg_to_save = {
            let Ok(guard) = pending_cfg.lock() else {
                return;
            };
            guard.clone()
        };
        let Some(cfg_to_save) = cfg_to_save else {
            return;
        };

        tx.send(UiSignal::SetSyncing(true));
        let result = manager.save_config(cfg_to_save);
        tx.send(UiSignal::SetSyncing(false));

        match result {
            Ok(st) => {
                let queued_offline = st.smart_sync.last_event_reason.as_deref()
                    == Some("cached_offline")
                    && !st.connected;
                tx.send(UiSignal::RefreshSmartStatus {
                    state: st,
                    queued_offline,
                });
            }
            Err(err) => {
                tx.send(UiSignal::ShowToast {
                    text: err,
                    is_error: true,
                });
            }
        }
    });
}

pub fn run() {
    let data_dir = resolve_app_data_dir();
    let smart_store = SmartStateStore::new(data_dir.join("ksnake_x11_smart_state.json"));
    let backup_store = Arc::new(BackupStore::new(data_dir.join("ksnake_x11_backups.json")));
    let initial_locale = load_locale(&data_dir);

    let manager = Arc::new(HidConnectionManager::new());
    manager.init_storage(smart_store);

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let ui = MainWindow::new().expect("Failed to create Slint MainWindow");
    ui.set_app_icon(app_icon::load_slint_window_icon());

    let initial_state = manager
        .get_state()
        .unwrap_or_else(|_| HidConnectionManager::new().get_state().unwrap());
    let initial_backups = backup_store.load_all().unwrap_or_default();

    let dpi_stages_model = Rc::new(VecModel::from(Vec::<DpiStageItem>::new()));
    let button_pin_labels_model = Rc::new(VecModel::from(Vec::<SharedString>::new()));
    let mouse_actions_model = Rc::new(VecModel::from(Vec::<ActionChipItem>::new()));
    let media_actions_model = Rc::new(VecModel::from(Vec::<ActionChipItem>::new()));
    let keyboard_keys_model = Rc::new(VecModel::from(Vec::<KeyOptionItem>::new()));
    let backups_model = Rc::new(VecModel::from(Vec::<BackupItem>::new()));

    ui.set_dpi_stages(ModelRc::from(dpi_stages_model.clone()));
    ui.set_button_pin_labels(ModelRc::from(button_pin_labels_model.clone()));
    ui.set_mouse_actions(ModelRc::from(mouse_actions_model.clone()));
    ui.set_media_actions(ModelRc::from(media_actions_model.clone()));
    ui.set_keyboard_keys(ModelRc::from(keyboard_keys_model.clone()));
    ui.set_backups(ModelRc::from(backups_model.clone()));

    let ctrl = Rc::new(RefCell::new(UiController {
        locale: initial_locale,
        state: initial_state.clone(),
        backups: initial_backups,
        last_auto_sync_count: initial_state.smart_sync.auto_sync_count,
        last_sync_ts: initial_state.smart_sync.last_synced_at_ms,
        window_visible: !start_minimized,
        toast_timer: Timer::default(),
        tray: None,
        last_tray_visible: None,
        last_tray_tooltip: None,
        battery_alert: BatteryAlertTracker::default(),
        dpi_stages_model,
        button_pin_labels_model,
        mouse_actions_model,
        media_actions_model,
        keyboard_keys_model,
        backups_model,
    }));

    {
        let mut c = ctrl.borrow_mut();
        c.apply_state_to_ui(&ui, initial_state, true);
        c.refresh_backups_model(&ui);
        c.sync_selected_button_editor(&ui, 3);
    }

    let debounce_seq = Arc::new(AtomicU64::new(0));
    let pending_cfg: Arc<Mutex<Option<MouseConfig>>> = Arc::new(Mutex::new(None));

    // Pure event-driven UI dispatcher (ZERO 60ms polling timer on winit event loop!)
    let (raw_tx, ui_rx) = std::sync::mpsc::channel::<UiSignal>();
    let ui_tx = UiDispatcher { tx: raw_tx };
    let ui_rx = Rc::new(RefCell::new(ui_rx));

    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let mgr_c = manager.clone();
        let rx_c = ui_rx.clone();
        UI_DRAIN_CB.with(|cell| {
            *cell.borrow_mut() = Some(Box::new(move || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                let signals: Vec<UiSignal> = {
                    let rx = rx_c.borrow();
                    let mut batch = Vec::new();
                    while let Ok(sig) = rx.try_recv() {
                        batch.push(sig);
                    }
                    batch
                };

                for sig in signals {
                    match sig {
                        UiSignal::StateUpdated {
                            state,
                            toast,
                            is_error,
                            from_watcher,
                        } => {
                            let mut c = ctrl_c.borrow_mut();
                            let prev_count = c.last_auto_sync_count;
                            let prev_ts = c.last_sync_ts;
                            let locale = c.locale;
                            let auto_restored = state.smart_sync.auto_sync_count > prev_count;
                            let dpi_adopted = from_watcher
                                && state.smart_sync.last_event_reason.as_deref()
                                    == Some("dpi_stage_adopted")
                                && state.smart_sync.last_synced_at_ms != prev_ts;

                            let controls_changed = !from_watcher
                                || state.config != c.state.config
                                || state.buttons != c.state.buttons;

                            if controls_changed {
                                c.apply_state_to_ui(&ui, state.clone(), true);
                            } else {
                                c.apply_telemetry_only(&ui, &state);
                            }
                            c.sync_tray_state(&mgr_c);

                            // Fire native Windows notification on low/critical battery (with hysteresis)
                            if let Some(alert_kind) = c.battery_alert.evaluate(&state) {
                                let (title, body) = format_battery_alert(alert_kind, locale);
                                send_windows_notification(&title, &body);
                                if c.window_visible && toast.is_none() {
                                    c.show_toast(&ui, body, true);
                                }
                            }

                            if let Some(msg) = toast {
                                c.show_toast(&ui, msg, is_error);
                            } else if auto_restored {
                                let fields = format_drift_fields(
                                    locale,
                                    &state.smart_sync.last_drift_fields,
                                );
                                let msg = match locale {
                                    Locale::Pt => {
                                        if fields.is_empty() {
                                            "Modo Inteligente restaurou o cache no mouse automaticamente"
                                                .to_string()
                                        } else {
                                            format!(
                                                "Modo Inteligente restaurou o mouse automaticamente ({})",
                                                fields
                                            )
                                        }
                                    }
                                    Locale::En => {
                                        if fields.is_empty() {
                                            "Smart Sync automatically restored your cached settings"
                                                .to_string()
                                        } else {
                                            format!(
                                                "Smart Sync automatically restored your mouse ({})",
                                                fields
                                            )
                                        }
                                    }
                                };
                                c.show_toast(&ui, msg, false);
                            } else if dpi_adopted {
                                let dpis = [
                                    state.config.dpi1_value,
                                    state.config.dpi2_value,
                                    state.config.dpi3_value,
                                    state.config.dpi4_value,
                                    state.config.dpi5_value,
                                    state.config.dpi6_value,
                                ];
                                let dpi_val = dpis
                                    .get(state.config.dpi_index as usize)
                                    .copied()
                                    .unwrap_or(state.config.dpi1_value);
                                let msg = match locale {
                                    Locale::Pt => format!(
                                        "Estágio físico de DPI sincronizado no cache ({} DPI)",
                                        dpi_val
                                    ),
                                    Locale::En => format!(
                                        "Physical DPI stage synced to cache ({} DPI)",
                                        dpi_val
                                    ),
                                };
                                c.show_toast(&ui, msg, false);
                            }
                        }
                        UiSignal::RefreshSmartStatus {
                            state,
                            queued_offline,
                        } => {
                            let mut c = ctrl_c.borrow_mut();
                            let locale = c.locale;
                            c.apply_telemetry_only(&ui, &state);
                            c.sync_tray_state(&mgr_c);
                            if queued_offline {
                                let msg = match locale {
                                    Locale::Pt => {
                                        "Salvo no cache — será aplicado assim que o mouse reconectar"
                                            .to_string()
                                    }
                                    Locale::En => {
                                        "Saved to cache — will auto-apply when the mouse reconnects"
                                            .to_string()
                                    }
                                };
                                c.show_toast(&ui, msg, false);
                            }
                        }
                        UiSignal::ShowToast { text, is_error } => {
                            ctrl_c.borrow().show_toast(&ui, text, is_error);
                        }
                        UiSignal::SetSyncing(s) => {
                            ui.set_syncing(s);
                        }
                        UiSignal::ShowWindow => {
                            let _ = ui.show();
                            ui.window().set_minimized(false);
                            win_window::focus_window_by_title(WINDOW_TITLE);
                            let mut c = ctrl_c.borrow_mut();
                            c.window_visible = true;
                            c.sync_tray_state(&mgr_c);
                        }
                        UiSignal::QuitApp => {
                            let _ = slint::quit_event_loop();
                        }
                    }
                }
            }));
        });
    }

    // Window controls (dragging is handled natively by Slint WindowMoveArea)

    {
        let ui_weak = ui.as_weak();
        ui.on_window_minimize(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.window().set_minimized(true);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_window_toggle_maximize(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let is_max = ui.window().is_maximized();
                ui.window().set_maximized(!is_max);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let mgr_c = manager.clone();
        let ctrl_c = ctrl.clone();
        ui.on_window_close(move || {
            if mgr_c.should_minimize_to_tray() {
                if let Some(ui) = ui_weak.upgrade() {
                    let _ = ui.hide();
                }
                let mut c = ctrl_c.borrow_mut();
                c.window_visible = false;
                c.sync_tray_state(&mgr_c);
            } else {
                let _ = slint::quit_event_loop();
            }
        });
    }

    {
        let mgr_c = manager.clone();
        let ctrl_c = ctrl.clone();
        ui.window().on_close_requested(move || {
            if mgr_c.should_minimize_to_tray() {
                let mut c = ctrl_c.borrow_mut();
                c.window_visible = false;
                c.sync_tray_state(&mgr_c);
                CloseRequestResponse::HideWindow
            } else {
                let _ = slint::quit_event_loop();
                CloseRequestResponse::HideWindow
            }
        });
    }

    // Locale switch
    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let dir_c = data_dir.clone();
        ui.on_change_locale(move |loc_str| {
            let next = Locale::from_str(loc_str.as_str());
            save_locale(&dir_c, next);
            if let Some(ui) = ui_weak.upgrade() {
                let mut c = ctrl_c.borrow_mut();
                c.locale = next;
                let st = c.state.clone();
                c.apply_state_to_ui(&ui, st, true);
                c.refresh_backups_model(&ui);
            }
        });
    }

    // Connect USB / 2.4G
    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_connect_usb(move || {
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let locale = ctrl_c.borrow().locale;
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.connect(false);
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let toast = if st.smart_sync.last_event_reason.as_deref()
                            == Some("startup_restored")
                            && st.smart_sync.auto_sync_count > 0
                        {
                            None
                        } else {
                            Some(match locale {
                                Locale::Pt => format!("Conectado via {}", st.connect_mode),
                                Locale::En => format!("Connected via {}", st.connect_mode),
                            })
                        };
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast,
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    // Simulation Mode
    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_connect_demo(move || {
            let locale = ctrl_c.borrow().locale;
            if let Ok(st) = mgr_c.connect(true) {
                let _ = tx_c.send(UiSignal::StateUpdated {
                    state: st,
                    toast: Some(match locale {
                        Locale::Pt => "Modo Simulação ativado".to_string(),
                        Locale::En => "Simulation mode active".to_string(),
                    }),
                    is_error: false,
                    from_watcher: false,
                });
            }
        });
    }

    ui.on_open_url(|url| {
        win_window::open_external_url(url.as_str());
    });

    // Factory Reset
    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_restore_factory(move || {
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let locale = ctrl_c.borrow().locale;
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.restore_factory();
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast: Some(match locale {
                                Locale::Pt => "Configurações de fábrica restauradas".to_string(),
                                Locale::En => "Factory defaults restored".to_string(),
                            }),
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    // DPI Stage callbacks
    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_toggle_dpi_stage(move |idx| {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            let stage_num = (idx + 1).clamp(1, 6) as u8;
            let next_count = if stage_num <= cfg.dpi_count && cfg.dpi_count > 1 {
                stage_num.saturating_sub(1).max(1)
            } else {
                stage_num
            };
            cfg.dpi_count = next_count;
            cfg.dpi_flag = next_count;
            cfg.dpi_index = cfg.dpi_index.min(next_count.saturating_sub(1));
            spawn_config_commit(
                mgr_c.clone(),
                ui_weak.clone(),
                ctrl_c.clone(),
                tx_c.clone(),
                cfg,
                seq_c.clone(),
                pend_c.clone(),
                true,
            );
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_activate_dpi_stage(move |idx| {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            let i = idx.clamp(0, 5) as u8;
            cfg.dpi_count = cfg.dpi_count.max(i + 1);
            cfg.dpi_flag = cfg.dpi_count;
            cfg.dpi_index = i;
            spawn_config_commit(
                mgr_c.clone(),
                ui_weak.clone(),
                ctrl_c.clone(),
                tx_c.clone(),
                cfg,
                seq_c.clone(),
                pend_c.clone(),
                true,
            );
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_set_dpi_stage(move |idx, raw_val, immediate| {
            let val = ((raw_val + 50) / 100 * 100).clamp(200, 12000) as u16;
            let mut cfg = ctrl_c.borrow().state.config.clone();
            let i = idx.clamp(0, 5) as u8;
            cfg.dpi_index = i;
            match i {
                0 => cfg.dpi1_value = val,
                1 => cfg.dpi2_value = val,
                2 => cfg.dpi3_value = val,
                3 => cfg.dpi4_value = val,
                4 => cfg.dpi5_value = val,
                _ => cfg.dpi6_value = val,
            }
            spawn_config_commit(
                mgr_c.clone(),
                ui_weak.clone(),
                ctrl_c.clone(),
                tx_c.clone(),
                cfg,
                seq_c.clone(),
                pend_c.clone(),
                immediate,
            );
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_set_report_rate(move |rate| {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.report_rate = rate.clamp(0, 3) as u8;
            spawn_config_commit(
                mgr_c.clone(),
                ui_weak.clone(),
                ctrl_c.clone(),
                tx_c.clone(),
                cfg,
                seq_c.clone(),
                pend_c.clone(),
                true,
            );
        });
    }

    // Button Assignment callbacks
    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        ui.on_select_button(move |idx| {
            if let Some(ui) = ui_weak.upgrade() {
                let i = idx.clamp(0, 5) as usize;
                ui.set_selected_btn_index(i as i32);
                ctrl_c.borrow().sync_selected_button_editor(&ui, i);
            }
        });
    }

    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_reset_buttons(move || {
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let locale = ctrl_c.borrow().locale;
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.reset_buttons();
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast: Some(match locale {
                                Locale::Pt => "Botões restaurados para o padrão".to_string(),
                                Locale::En => "Buttons reset to default".to_string(),
                            }),
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_assign_predefined_action(move |action_name| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let sel = ui.get_selected_btn_index().clamp(0, 5) as usize;
            let locale = ctrl_c.borrow().locale;
            if sel == 0 {
                let msg = match locale {
                    Locale::Pt => "O Botão 1 (Clique Esquerdo) é bloqueado pelo firmware",
                    Locale::En => "Button 1 (Left Click) is locked by firmware",
                };
                ctrl_c.borrow().show_toast(&ui, msg.to_string(), true);
                return;
            }
            let found = MOUSE_ACTIONS
                .iter()
                .chain(MEDIA_ACTIONS.iter())
                .find(|a| a.name == action_name.as_str())
                .copied();
            let Some(act) = found else {
                return;
            };

            let mut next_btns = ctrl_c.borrow().state.buttons.clone();
            if sel < next_btns.len() {
                next_btns[sel] = ButtonAssignment {
                    index: sel,
                    name: act.name.to_string(),
                    r#type: act.r#type,
                    code1: act.code1,
                    code2: act.code2,
                    code3: act.code3,
                };
            }
            let display = translate_action_name(locale, act.name);
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.save_buttons(next_btns);
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let msg = if st.smart_sync.last_event_reason.as_deref()
                            == Some("cached_offline")
                            && !st.connected
                        {
                            match locale {
                                Locale::Pt => {
                                    "Salvo no cache — será aplicado assim que o mouse reconectar"
                                        .to_string()
                                }
                                Locale::En => {
                                    "Saved to cache — will auto-apply when the mouse reconnects"
                                        .to_string()
                                }
                            }
                        } else {
                            match locale {
                                Locale::Pt => format!("Atribuído: {}", display),
                                Locale::En => format!("Assigned: {}", display),
                            }
                        };
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast: Some(msg),
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        ui.on_select_keyboard_key(move |hid_code| {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_selected_hid_key(hid_code);
                ctrl_c.borrow().refresh_button_models(&ui);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        ui.on_captured_key(move |text, ctrl_k, shift_k, alt_k, meta_k| {
            if let Some(hid) = slint_key_text_to_hid(text.as_str()) {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_selected_hid_key(hid as i32);
                    ui.set_mod_ctrl(ctrl_k);
                    ui.set_mod_shift(shift_k);
                    ui.set_mod_alt(alt_k);
                    ui.set_mod_win(meta_k);
                    ui.set_listening_key(false);
                    ctrl_c.borrow().refresh_button_models(&ui);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_apply_key_combo(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let sel = ui.get_selected_btn_index().clamp(0, 5) as usize;
            let locale = ctrl_c.borrow().locale;
            if sel == 0 {
                let msg = match locale {
                    Locale::Pt => "O Botão 1 (Clique Esquerdo) é bloqueado pelo firmware",
                    Locale::En => "Button 1 (Left Click) is locked by firmware",
                };
                ctrl_c.borrow().show_toast(&ui, msg.to_string(), true);
                return;
            }
            let c_on = ui.get_mod_ctrl();
            let s_on = ui.get_mod_shift();
            let a_on = ui.get_mod_alt();
            let w_on = ui.get_mod_win();
            let hid = ui.get_selected_hid_key().clamp(0, 255) as u8;
            let mod_mask = (if c_on { 1 } else { 0 })
                | (if s_on { 2 } else { 0 })
                | (if a_on { 4 } else { 0 })
                | (if w_on { 8 } else { 0 });

            let mut parts: Vec<&str> = Vec::new();
            if c_on {
                parts.push("Ctrl");
            }
            if s_on {
                parts.push("Shift");
            }
            if a_on {
                parts.push("Alt");
            }
            if w_on {
                parts.push("Win");
            }
            if let Some(k) = KEYBOARD_HID_KEYS.iter().find(|k| k.hid_code == hid) {
                parts.push(k.label);
            }
            let label = if parts.is_empty() {
                "Key".to_string()
            } else {
                parts.join(" + ")
            };

            let mut next_btns = ctrl_c.borrow().state.buttons.clone();
            if sel < next_btns.len() {
                next_btns[sel] = ButtonAssignment {
                    index: sel,
                    name: label.clone(),
                    r#type: 16,
                    code1: mod_mask,
                    code2: hid,
                    code3: 0,
                };
            }

            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.save_buttons(next_btns);
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let msg = match locale {
                            Locale::Pt => format!("Atribuído: {}", label),
                            Locale::En => format!("Assigned: {}", label),
                        };
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast: Some(msg),
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    // Smart Sync settings callbacks
    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_toggle_smart_enabled(move || {
            let next = !ctrl_c.borrow().state.smart_sync.enabled;
            let locale = ctrl_c.borrow().locale;
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            std::thread::spawn(move || match mgr.update_smart_settings(Some(next), None, None) {
                Ok(st) => {
                    let msg = match (locale, next) {
                        (Locale::Pt, true) => "Modo Inteligente ativado",
                        (Locale::Pt, false) => "Modo Inteligente desativado",
                        (Locale::En, true) => "Smart Sync enabled",
                        (Locale::En, false) => "Smart Sync disabled",
                    };
                    let _ = tx.send(UiSignal::StateUpdated {
                        state: st,
                        toast: Some(msg.to_string()),
                        is_error: false,
                        from_watcher: false,
                    });
                }
                Err(e) => {
                    let _ = tx.send(UiSignal::ShowToast {
                        text: e,
                        is_error: true,
                    });
                }
            });
        });
    }

    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_toggle_minimize_tray(move || {
            let next = !ctrl_c.borrow().state.smart_sync.minimize_to_tray;
            let locale = ctrl_c.borrow().locale;
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            std::thread::spawn(move || match mgr.update_smart_settings(None, Some(next), None) {
                Ok(st) => {
                    let msg = match (locale, next) {
                        (Locale::Pt, true) => "Minimizar para a bandeja ativado",
                        (Locale::Pt, false) => "Minimizar para a bandeja desativado",
                        (Locale::En, true) => "Minimize to tray enabled",
                        (Locale::En, false) => "Minimize to tray disabled",
                    };
                    let _ = tx.send(UiSignal::StateUpdated {
                        state: st,
                        toast: Some(msg.to_string()),
                        is_error: false,
                        from_watcher: false,
                    });
                }
                Err(e) => {
                    let _ = tx.send(UiSignal::ShowToast {
                        text: e,
                        is_error: true,
                    });
                }
            });
        });
    }

    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_toggle_autostart(move || {
            let next = !ctrl_c.borrow().state.smart_sync.start_with_windows;
            let locale = ctrl_c.borrow().locale;
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            std::thread::spawn(move || match mgr.update_smart_settings(None, None, Some(next)) {
                Ok(st) => {
                    let msg = match (locale, next) {
                        (Locale::Pt, true) => {
                            "Inicialização com o Windows ativada (minimizado na bandeja)"
                        }
                        (Locale::Pt, false) => "Inicialização com o Windows desativada",
                        (Locale::En, true) => "Start with Windows enabled (minimized to tray)",
                        (Locale::En, false) => "Start with Windows disabled",
                    };
                    let _ = tx.send(UiSignal::StateUpdated {
                        state: st,
                        toast: Some(msg.to_string()),
                        is_error: false,
                        from_watcher: false,
                    });
                }
                Err(e) => {
                    let _ = tx.send(UiSignal::ShowToast {
                        text: e,
                        is_error: true,
                    });
                }
            });
        });
    }

    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_force_smart_sync(move || {
            let locale = ctrl_c.borrow().locale;
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.force_sync_cache_to_mouse();
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast: Some(match locale {
                                Locale::Pt => "Cache persistente aplicado ao mouse".to_string(),
                                Locale::En => "Cached settings synced to mouse".to_string(),
                            }),
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_capture_mouse_cache(move || {
            let locale = ctrl_c.borrow().locale;
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.capture_mouse_to_cache();
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast: Some(match locale {
                                Locale::Pt => {
                                    "Configuração atual do mouse salva no cache".to_string()
                                }
                                Locale::En => "Current mouse memory saved to cache".to_string(),
                            }),
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    // Advanced Sensor / Hardware / RGB / Power callbacks
    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_toggle_motion_sync(move || {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.sensor_flag ^= SENSOR_FLAG_MOTION_SYNC;
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_toggle_ripple_control(move || {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.sensor_flag ^= SENSOR_FLAG_RIPPLE_CONTROL;
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_toggle_angle_snapping(move || {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.sensor_flag ^= SENSOR_FLAG_LINEAR_CORRECTION;
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_set_lod(move |lod| {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.lod_value = lod.clamp(1, 2) as u8;
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_set_debounce(move |ms, immediate| {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.key_respond = ms.clamp(2, 30) as u8;
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), immediate);
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_set_scroll_flag(move |flag| {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.scroll_flag = flag.clamp(0, 1) as u8;
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        let ctrl_c = ctrl.clone();
        ui.on_set_light_mode(move |mode| {
            let clamped = mode.clamp(0, 6) as u8;
            let locale = ctrl_c.borrow().locale;
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.set_light_mode(clamped);
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let toast = Some(format!(
                            "RGB: {}",
                            light_mode_label(locale, clamped)
                        ));
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast,
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_toggle_move_light(move || {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.move_light_flag = if cfg.move_light_flag == 1 { 0 } else { 1 };
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_set_sleep_light(move |mins| {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.sleep_light = mins.clamp(1, 60) as u8;
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    {
        let mgr_c = manager.clone();
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let tx_c = ui_tx.clone();
        let seq_c = debounce_seq.clone();
        let pend_c = pending_cfg.clone();
        ui.on_toggle_wake_on_move(move || {
            let mut cfg = ctrl_c.borrow().state.config.clone();
            cfg.wakeup_flag = if cfg.wakeup_flag == 1 { 0 } else { 1 };
            spawn_config_commit(mgr_c.clone(), ui_weak.clone(), ctrl_c.clone(), tx_c.clone(), cfg, seq_c.clone(), pend_c.clone(), true);
        });
    }

    // Backups callbacks
    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let bkp_store = backup_store.clone();
        ui.on_create_backup(move |raw_name| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let trimmed = raw_name.trim();
            let locale = ctrl_c.borrow().locale;
            let label = if trimmed.is_empty() {
                let ts = format_timestamp(Some(crate::smart_sync::now_unix_ms()), locale);
                match locale {
                    Locale::Pt => format!("Perfil {}", ts),
                    Locale::En => format!("Profile {}", ts),
                }
            } else {
                trimmed.to_string()
            };
            let st = ctrl_c.borrow().state.clone();
            match bkp_store.save_new(
                label.clone(),
                Some(st.firmware_version),
                st.config,
                st.buttons,
            ) {
                Ok(list) => {
                    let mut c = ctrl_c.borrow_mut();
                    c.backups = list;
                    c.refresh_backups_model(&ui);
                    ui.set_new_backup_name(SharedString::from(""));
                    let msg = match locale {
                        Locale::Pt => format!("Perfil \"{}\" salvo", label),
                        Locale::En => format!("Saved \"{}\"", label),
                    };
                    c.show_toast(&ui, msg, false);
                }
                Err(e) => {
                    ctrl_c.borrow().show_toast(&ui, e, true);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let bkp_store = backup_store.clone();
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        ui.on_import_backup(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let locale = ctrl_c.borrow().locale;
            let Some(path) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .pick_file()
            else {
                return;
            };
            match fs::read_to_string(&path)
                .map_err(|e| format!("Falha ao ler arquivo: {}", e))
                .and_then(|raw| bkp_store.import_single_json(&raw, true))
            {
                Ok(entry) => {
                    if let Ok(list) = bkp_store.load_all() {
                        let mut c = ctrl_c.borrow_mut();
                        c.backups = list;
                        c.refresh_backups_model(&ui);
                    }
                    let mgr = mgr_c.clone();
                    let tx = tx_c.clone();
                    let name = entry.name.clone();
                    let _ = tx.send(UiSignal::SetSyncing(true));
                    std::thread::spawn(move || {
                        let res = mgr.apply_backup(entry.config, entry.buttons);
                        let _ = tx.send(UiSignal::SetSyncing(false));
                        match res {
                            Ok(st) => {
                                let msg = match locale {
                                    Locale::Pt => {
                                        format!("Perfil \"{}\" importado e aplicado", name)
                                    }
                                    Locale::En => format!("Imported & applied \"{}\"", name),
                                };
                                let _ = tx.send(UiSignal::StateUpdated {
                                    state: st,
                                    toast: Some(msg),
                                    is_error: false,
                                    from_watcher: false,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(UiSignal::ShowToast {
                                    text: e,
                                    is_error: true,
                                });
                            }
                        }
                    });
                }
                Err(e) => {
                    ctrl_c.borrow().show_toast(&ui, e, true);
                }
            }
        });
    }

    {
        let ctrl_c = ctrl.clone();
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        ui.on_apply_backup(move |id| {
            let locale = ctrl_c.borrow().locale;
            let entry = ctrl_c
                .borrow()
                .backups
                .iter()
                .find(|b| b.id == id.as_str())
                .cloned();
            let Some(entry) = entry else {
                return;
            };
            let mgr = mgr_c.clone();
            let tx = tx_c.clone();
            let _ = tx.send(UiSignal::SetSyncing(true));
            std::thread::spawn(move || {
                let res = mgr.apply_backup(entry.config, entry.buttons);
                let _ = tx.send(UiSignal::SetSyncing(false));
                match res {
                    Ok(st) => {
                        let msg = match locale {
                            Locale::Pt => format!("Perfil \"{}\" aplicado ao mouse", entry.name),
                            Locale::En => format!("Applied \"{}\"", entry.name),
                        };
                        let _ = tx.send(UiSignal::StateUpdated {
                            state: st,
                            toast: Some(msg),
                            is_error: false,
                            from_watcher: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(UiSignal::ShowToast {
                            text: e,
                            is_error: true,
                        });
                    }
                }
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        ui.on_export_backup(move |id| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let locale = ctrl_c.borrow().locale;
            let entry = ctrl_c
                .borrow()
                .backups
                .iter()
                .find(|b| b.id == id.as_str())
                .cloned();
            let Some(entry) = entry else {
                return;
            };
            let slug: String = entry
                .name
                .to_lowercase()
                .chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                        ch
                    } else {
                        '-'
                    }
                })
                .collect();
            let default_name = format!("ksnake-x11-{}.json", slug);
            let Some(path) = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("JSON", &["json"])
                .save_file()
            else {
                return;
            };
            match BackupStore::export_single_json(&entry)
                .and_then(|json| fs::write(&path, json).map_err(|e| format!("Erro: {}", e)))
            {
                Ok(()) => {
                    let msg = match locale {
                        Locale::Pt => format!("Perfil \"{}\" exportado", entry.name),
                        Locale::En => format!("Exported \"{}\"", entry.name),
                    };
                    ctrl_c.borrow().show_toast(&ui, msg, false);
                }
                Err(e) => {
                    ctrl_c.borrow().show_toast(&ui, e, true);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let ctrl_c = ctrl.clone();
        let bkp_store = backup_store.clone();
        ui.on_delete_backup(move |id| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            match bkp_store.delete_by_id(id.as_str()) {
                Ok(list) => {
                    let mut c = ctrl_c.borrow_mut();
                    c.backups = list;
                    c.refresh_backups_model(&ui);
                }
                Err(e) => {
                    ctrl_c.borrow().show_toast(&ui, e, true);
                }
            }
        });
    }

    // Tray events listener thread
    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        std::thread::spawn(move || {
            let menu_rx = MenuEvent::receiver();
            let tray_rx = TrayIconEvent::receiver();
            loop {
                while let Ok(ev) = menu_rx.try_recv() {
                    match ev.id.0.as_str() {
                        "open" => {
                            let _ = tx_c.send(UiSignal::ShowWindow);
                        }
                        "sync_now" => {
                            if let Ok(st) = mgr_c.force_sync_cache_to_mouse() {
                                let _ = tx_c.send(UiSignal::StateUpdated {
                                    state: st,
                                    toast: Some("Cache persistente aplicado ao mouse".to_string()),
                                    is_error: false,
                                    from_watcher: false,
                                });
                            }
                        }
                        "toggle_smart" => {
                            let next = !mgr_c.is_smart_mode_enabled();
                            if let Ok(st) = mgr_c.update_smart_settings(Some(next), None, None) {
                                let _ = tx_c.send(UiSignal::StateUpdated {
                                    state: st,
                                    toast: None,
                                    is_error: false,
                                    from_watcher: false,
                                });
                            }
                        }
                        "quit" => {
                            let _ = tx_c.send(UiSignal::QuitApp);
                            return;
                        }
                        _ => {}
                    }
                }
                while let Ok(ev) = tray_rx.try_recv() {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = ev
                    {
                        let _ = tx_c.send(UiSignal::ShowWindow);
                    }
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        });
    }

    // Initial connect + 100% passive background watcher thread (ZERO outbound HID writes while gaming!)
    {
        let mgr_c = manager.clone();
        let tx_c = ui_tx.clone();
        std::thread::spawn(move || {
            if let Ok(st) = mgr_c.connect_initial() {
                let _ = tx_c.send(UiSignal::StateUpdated {
                    state: st,
                    toast: None,
                    is_error: false,
                    from_watcher: false,
                });
            }

            loop {
                std::thread::sleep(Duration::from_secs(2));
                if let Some(updated) = mgr_c.background_poll_tick() {
                    let _ = tx_c.send(UiSignal::StateUpdated {
                        state: updated,
                        toast: None,
                        is_error: false,
                        from_watcher: true,
                    });
                }
            }
        });
    }

    if !start_minimized {
        let _ = ui.show();
    }

    // Build native Windows System Tray icon & menu AFTER showing the main window
    // so the hidden tray HWND never interferes with initial window activation.
    let open_item = MenuItem::with_id("open", "Abrir K-Snake X11", true, None);
    let sync_item = MenuItem::with_id("sync_now", "Sincronizar Cache Agora", true, None);
    let toggle_smart_item =
        MenuItem::with_id("toggle_smart", "Alternar Modo Inteligente", true, None);
    let sep = PredefinedMenuItem::separator();
    let quit_item = MenuItem::with_id("quit", "Sair", true, None);
    let tray_menu = Menu::new();
    let _ = tray_menu.append_items(&[&open_item, &sync_item, &toggle_smart_item, &sep, &quit_item]);

    let tray_icon = app_icon::load_tray_icon().and_then(|icon| {
        TrayIconBuilder::new()
            .with_menu(Box::new(tray_menu))
            .with_tooltip("K-Snake X11 Control Center - Modo Inteligente")
            .with_icon(icon)
            .build()
            .ok()
    });
    {
        let mut c = ctrl.borrow_mut();
        c.tray = tray_icon;
        c.sync_tray_state(&manager);
    }

    if !start_minimized {
        win_window::focus_window_by_title(WINDOW_TITLE);
    }

    let _ = slint::run_event_loop_until_quit();
    UI_DRAIN_CB.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

enum UiSignal {
    StateUpdated {
        state: FullMouseState,
        toast: Option<String>,
        is_error: bool,
        from_watcher: bool,
    },
    RefreshSmartStatus {
        state: FullMouseState,
        queued_offline: bool,
    },
    ShowToast {
        text: String,
        is_error: bool,
    },
    SetSyncing(bool),
    ShowWindow,
    QuitApp,
}
