use crate::autostart;
use crate::idle::{should_run_idle_drift_check, system_idle_ms};
use crate::protocol::{
    button_label_from_codes, decode_battery, decode_config, decode_keys, decode_online,
    decode_version, default_buttons, encode_get_battery, encode_get_config, encode_get_keys,
    encode_get_online, encode_get_version, encode_reset_keys, encode_set_config,
    encode_set_keys, encode_set_light_mode, try_decode_config, try_decode_keys, BatteryInfo,
    ButtonAssignment, MouseConfig, PACKET_LEN, PID_X11, USAGE_ID, USAGE_PAGE, VID_24G, VID_USB,
};
use crate::smart_sync::{
    detect_drift_fields, evaluate_reconciliation, now_unix_ms, sanitize_buttons, sanitize_config,
    CachedMouseSnapshot, DriftBackoffTracker, ReconcileDecision, SmartStateStore, SmartSyncHealth,
    SmartSyncPersistedState, SmartSyncStatus,
};
use hidapi::{HidApi, HidDevice};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Duration;

const IDLE_CHECK_MIN_IDLE_MS: u64 = 20_000;
const IDLE_CONFIRM_MIN_IDLE_MS: u64 = 15_000;
const IDLE_CHECK_MIN_INTERVAL_MS: u64 = 180_000;
const RECONNECT_SCAN_INTERVAL_MS: u64 = 5_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FullMouseState {
    pub connected: bool,
    pub demo_mode: bool,
    pub connect_mode: String,
    pub online: bool,
    pub firmware_version: String,
    pub battery: BatteryInfo,
    pub config: MouseConfig,
    pub buttons: Vec<ButtonAssignment>,
    pub smart_sync: SmartSyncStatus,
}

pub struct HidConnectionManager {
    inner: Mutex<ManagerInner>,
}

struct ManagerInner {
    pub demo_mode: bool,
    pub user_requested_demo: bool,
    pub cached_device: Option<HidDevice>,
    pub state: FullMouseState,
    pub store: Option<SmartStateStore>,
    pub persisted: SmartSyncPersistedState,
    pub pending_sync: bool,
    pub last_synced_at_ms: Option<u64>,
    pub last_event_reason: Option<String>,
    pub auto_sync_count: u32,
    pub last_drift_fields: Vec<String>,
    pub backoff: DriftBackoffTracker,
    pub poll_tick: u64,
    pub was_online: bool,
    pub consecutive_hid_errors: u8,
    pub last_idle_check_ms: Option<u64>,
    pub last_reconnect_attempt_ms: Option<u64>,
}

impl Default for HidConnectionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl HidConnectionManager {
    pub fn new() -> Self {
        let mut inner = ManagerInner {
            demo_mode: false,
            user_requested_demo: false,
            cached_device: None,
            state: FullMouseState {
                connected: false,
                demo_mode: false,
                connect_mode: "Aguardando".to_string(),
                online: false,
                firmware_version: "0.0.0".to_string(),
                battery: BatteryInfo {
                    battery_value: 0,
                    charge_flag: 0,
                },
                config: MouseConfig::default(),
                buttons: default_buttons(),
                smart_sync: SmartSyncStatus::default(),
            },
            store: None,
            persisted: SmartSyncPersistedState::default(),
            pending_sync: false,
            last_synced_at_ms: None,
            last_event_reason: None,
            auto_sync_count: 0,
            last_drift_fields: Vec::new(),
            backoff: DriftBackoffTracker::default(),
            poll_tick: 0,
            was_online: false,
            consecutive_hid_errors: 0,
            last_idle_check_ms: None,
            last_reconnect_attempt_ms: None,
        };
        Self::rebuild_smart_status(&mut inner);
        Self {
            inner: Mutex::new(inner),
        }
    }

    pub fn init_storage(&self, store: SmartStateStore) {
        if let Ok(mut guard) = self.inner.lock() {
            let mut loaded = store.load().unwrap_or_default();
            // Keep start_with_windows aligned with the actual Windows Registry entry
            let actual_autostart = autostart::is_autostart_enabled();
            if loaded.settings.start_with_windows != actual_autostart {
                loaded.settings.start_with_windows = actual_autostart;
                if actual_autostart {
                    loaded.settings.minimize_to_tray = true;
                }
                let _ = store.save(&loaded);
            }

            if let Some(ref snap) = loaded.snapshot {
                guard.state.config = snap.config.clone();
                guard.state.buttons = snap.buttons.clone();
                if let Some(ref fw) = snap.firmware_version {
                    guard.state.firmware_version = fw.clone();
                }
            }
            guard.persisted = loaded;
            guard.store = Some(store);
            Self::rebuild_smart_status(&mut guard);
        }
    }

    pub fn should_minimize_to_tray(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.persisted.settings.minimize_to_tray || g.persisted.settings.start_with_windows)
            .unwrap_or(false)
    }

    pub fn should_show_tray_icon(&self) -> bool {
        self.should_minimize_to_tray()
    }

    pub fn is_smart_mode_enabled(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.persisted.settings.enabled)
            .unwrap_or(true)
    }

    pub fn poll_interval_secs(&self) -> u64 {
        self.inner
            .lock()
            .map(|g| g.persisted.settings.poll_interval_secs.clamp(3, 60))
            .unwrap_or(5)
    }

    fn rebuild_smart_status(inner: &mut ManagerInner) {
        let settings = &inner.persisted.settings;
        let has_cache = inner.persisted.snapshot.is_some();
        let health = if !settings.enabled {
            SmartSyncHealth::Disabled
        } else if inner.demo_mode {
            SmartSyncHealth::SimulationPaused
        } else if !inner.state.connected {
            SmartSyncHealth::WaitingForDevice
        } else if !has_cache {
            SmartSyncHealth::Uninitialized
        } else if inner.pending_sync {
            SmartSyncHealth::PendingSync
        } else if matches!(
            inner.last_event_reason.as_deref(),
            Some("startup_restored" | "drift_restored" | "reconnect_restored" | "wakeup_restored")
        ) {
            SmartSyncHealth::RestoredFromCache
        } else {
            SmartSyncHealth::Synced
        };

        inner.state.smart_sync = SmartSyncStatus {
            enabled: settings.enabled,
            minimize_to_tray: settings.minimize_to_tray,
            start_with_windows: settings.start_with_windows,
            has_cache,
            pending_sync: inner.pending_sync,
            health,
            cache_updated_at_ms: inner.persisted.snapshot.as_ref().map(|s| s.updated_at_ms),
            last_synced_at_ms: inner.last_synced_at_ms,
            last_event_reason: inner.last_event_reason.clone(),
            auto_sync_count: inner.auto_sync_count,
            last_drift_fields: inner.last_drift_fields.clone(),
        };
    }

    fn persist_smart_state(inner: &ManagerInner) -> Result<(), String> {
        if let Some(ref store) = inner.store {
            store.save(&inner.persisted)?;
        }
        Ok(())
    }

    fn update_cache_from_current_state(inner: &mut ManagerInner, reason: Option<&str>) {
        if inner.demo_mode || !inner.persisted.settings.enabled {
            return;
        }
        let mut cfg = inner.state.config.clone();
        sanitize_config(&mut cfg);
        let btns = sanitize_buttons(&inner.state.buttons);
        let fw = if inner.state.firmware_version != "0.0.0" {
            Some(inner.state.firmware_version.clone())
        } else {
            inner
                .persisted
                .snapshot
                .as_ref()
                .and_then(|s| s.firmware_version.clone())
        };
        let now = now_unix_ms();
        inner.persisted.snapshot = Some(CachedMouseSnapshot {
            config: cfg,
            buttons: btns,
            firmware_version: fw,
            updated_at_ms: now,
        });
        inner.backoff.reset();
        if let Some(r) = reason {
            inner.last_event_reason = Some(r.to_string());
        } else if !inner.pending_sync {
            inner.last_synced_at_ms = Some(now);
            inner.last_event_reason = Some("saved_to_cache".to_string());
            inner.last_drift_fields.clear();
        }
        let _ = Self::persist_smart_state(inner);
    }

    fn open_hardware_device() -> Result<(HidDevice, u16), String> {
        let api = HidApi::new().map_err(|e| format!("Erro ao inicializar HID API: {}", e))?;

        for info in api.device_list() {
            let vid = info.vendor_id();
            let pid = info.product_id();
            if (vid == VID_USB || vid == VID_24G)
                && pid == PID_X11
                && info.usage_page() == USAGE_PAGE
                && info.usage() == USAGE_ID
            {
                let dev = info
                    .open_device(&api)
                    .map_err(|e| format!("Falha ao abrir porta HID: {}", e))?;
                return Ok((dev, vid));
            }
        }

        for info in api.device_list() {
            let vid = info.vendor_id();
            let pid = info.product_id();
            if (vid == VID_USB || vid == VID_24G)
                && pid == PID_X11
                && info.usage_page() == USAGE_PAGE
            {
                if let Ok(dev) = info.open_device(&api) {
                    return Ok((dev, vid));
                }
            }
        }

        Err("K-Snake X11 nao detectado via USB ou 2.4G.".to_string())
    }

    fn query_packet(
        dev: &HidDevice,
        packet: &[u8; PACKET_LEN],
        timeout_ms: i32,
    ) -> Result<[u8; PACKET_LEN], String> {
        let expected_cmd = packet[2];
        let mut drain_buf = [0u8; PACKET_LEN];
        while let Ok(n) = dev.read_timeout(&mut drain_buf, 5) {
            if n == 0 {
                break;
            }
        }

        dev.write(packet)
            .map_err(|e| format!("Erro de escrita HID: {}", e))?;

        let mut fallback_resp = [0u8; PACKET_LEN];
        for _ in 0..8 {
            let mut resp = [0u8; PACKET_LEN];
            match dev.read_timeout(&mut resp, timeout_ms) {
                Ok(n) if n > 0 => {
                    let norm = crate::protocol::normalize_hid_input_report(&resp);
                    if norm.len() > 2 && norm[0] == 170 && norm[1] == expected_cmd {
                        return Ok(resp);
                    }
                    if expected_cmd == 48
                        && norm.len() > 10
                        && norm[0] == 170
                        && norm[1] == 250
                        && norm[8] == 208
                    {
                        return Ok(resp);
                    }
                    fallback_resp = resp;
                }
                _ => break,
            }
        }
        Ok(fallback_resp)
    }

    fn query_packet_strict(
        dev: &HidDevice,
        packet: &[u8; PACKET_LEN],
        timeout_ms: i32,
    ) -> Result<Option<[u8; PACKET_LEN]>, String> {
        let expected_cmd = packet[2];
        let mut drain_buf = [0u8; PACKET_LEN];
        while let Ok(n) = dev.read_timeout(&mut drain_buf, 5) {
            if n == 0 {
                break;
            }
        }

        dev.write(packet)
            .map_err(|e| format!("Erro de escrita HID: {}", e))?;

        for _ in 0..8 {
            let mut resp = [0u8; PACKET_LEN];
            match dev.read_timeout(&mut resp, timeout_ms) {
                Ok(n) if n > 0 => {
                    let norm = crate::protocol::normalize_hid_input_report(&resp);
                    if norm.len() > 2 && norm[0] == 170 && norm[1] == expected_cmd {
                        return Ok(Some(resp));
                    }
                }
                _ => break,
            }
        }
        Ok(None)
    }

    fn read_verified_live_state(
        dev: &HidDevice,
    ) -> Result<(Option<MouseConfig>, Option<Vec<ButtonAssignment>>), String> {
        let mut parsed_cfg = None;
        for attempt in 0..2 {
            if let Some(pkt) = Self::query_packet_strict(dev, &encode_get_config(), 260)? {
                parsed_cfg = try_decode_config(&pkt);
                if parsed_cfg.is_some() {
                    break;
                }
            }
            if attempt == 0 {
                std::thread::sleep(Duration::from_millis(30));
            }
        }

        if parsed_cfg.is_none() {
            return Ok((None, None));
        }

        std::thread::sleep(Duration::from_millis(20));
        let mut parsed_btns = None;
        for attempt in 0..2 {
            if let Some(pkt) = Self::query_packet_strict(dev, &encode_get_keys(), 260)? {
                parsed_btns = try_decode_keys(&pkt);
                if parsed_btns.is_some() {
                    break;
                }
            }
            if attempt == 0 {
                std::thread::sleep(Duration::from_millis(30));
            }
        }

        Ok((parsed_cfg, parsed_btns))
    }

    fn write_fast(inner: &mut ManagerInner, packet: &[u8; PACKET_LEN]) -> Result<(), String> {
        if inner.demo_mode {
            return Ok(());
        }
        if inner.cached_device.is_none() {
            let (dev, vid) = Self::open_hardware_device()?;
            inner.state.connect_mode = if vid == VID_USB {
                "USB".to_string()
            } else {
                "2.4G".to_string()
            };
            inner.state.connected = true;
            inner.cached_device = Some(dev);
        }

        let write_res = if let Some(ref dev) = inner.cached_device {
            dev.write(packet).map(|_| {
                let mut ack = [0u8; PACKET_LEN];
                let _ = dev.read_timeout(&mut ack, 25);
            })
        } else {
            Ok(())
        };

        if write_res.is_err() {
            inner.cached_device = None;
            let (dev, vid) = Self::open_hardware_device()?;
            inner.state.connect_mode = if vid == VID_USB {
                "USB".to_string()
            } else {
                "2.4G".to_string()
            };
            inner.state.connected = true;
            dev.write(packet)
                .map_err(|e| format!("Erro ao gravar no mouse: {}", e))?;
            let mut ack = [0u8; PACKET_LEN];
            let _ = dev.read_timeout(&mut ack, 25);
            inner.cached_device = Some(dev);
        }
        Ok(())
    }

    fn write_snapshot_to_device(
        inner: &mut ManagerInner,
        cfg: &MouseConfig,
        buttons: &[ButtonAssignment],
    ) -> Result<(), String> {
        let mut clean_cfg = cfg.clone();
        sanitize_config(&mut clean_cfg);
        let clean_btns = sanitize_buttons(buttons);

        Self::write_fast(inner, &encode_set_config(&clean_cfg))?;
        std::thread::sleep(Duration::from_millis(15));
        Self::write_fast(inner, &encode_set_light_mode(clean_cfg.light_mode))?;
        std::thread::sleep(Duration::from_millis(15));
        Self::write_fast(inner, &encode_set_keys(&clean_btns))?;
        Ok(())
    }

    fn reconcile_live_hardware(
        inner: &mut ManagerInner,
        live_cfg: Option<MouseConfig>,
        live_btns: Option<Vec<ButtonAssignment>>,
        trigger_reason: &str,
        force: bool,
    ) -> bool {
        if inner.demo_mode {
            Self::rebuild_smart_status(inner);
            return false;
        }

        if !inner.persisted.settings.enabled {
            if let Some(cfg) = live_cfg {
                inner.state.config = cfg;
            }
            if let Some(btns) = live_btns {
                inner.state.buttons = btns;
            }
            Self::rebuild_smart_status(inner);
            return false;
        }

        let (Some(live_cfg), Some(live_btns)) = (live_cfg, live_btns) else {
            // Mouse is likely asleep or returned a transient unreadable packet.
            // Never mistake a failed read for a firmware reset or an offline user edit!
            if let Some(ref snap) = inner.persisted.snapshot {
                inner.state.config = snap.config.clone();
                inner.state.buttons = snap.buttons.clone();
            }
            Self::rebuild_smart_status(inner);
            return false;
        };

        let now = now_unix_ms();

        // If we had real offline user edits queued, push them only if hardware actually differs
        if inner.pending_sync {
            if let Some(snap) = inner.persisted.snapshot.clone() {
                let drifted = detect_drift_fields(
                    &snap.config,
                    &snap.buttons,
                    &live_cfg,
                    &live_btns,
                );
                let max_idx = snap.config.dpi_count.saturating_sub(1);
                let dpi_idx_differs = live_cfg.dpi_index.min(max_idx) != snap.config.dpi_index.min(max_idx);
                if drifted.is_empty() && !dpi_idx_differs {
                    inner.pending_sync = false;
                    inner.backoff.reset();
                    if inner.last_synced_at_ms.is_none() {
                        inner.last_synced_at_ms = Some(now);
                    }
                    inner.last_event_reason = Some("in_sync".to_string());
                    Self::rebuild_smart_status(inner);
                    return false;
                }
                if Self::write_snapshot_to_device(inner, &snap.config, &snap.buttons).is_ok() {
                    inner.state.config = snap.config;
                    inner.state.buttons = snap.buttons;
                    inner.pending_sync = false;
                    inner.last_synced_at_ms = Some(now);
                    inner.auto_sync_count = inner.auto_sync_count.saturating_add(1);
                    inner.last_event_reason = Some(trigger_reason.to_string());
                    inner.last_drift_fields = drifted;
                    inner.backoff.record_resync(&live_cfg, &live_btns, now);
                    Self::rebuild_smart_status(inner);
                    return true;
                } else {
                    Self::rebuild_smart_status(inner);
                    return false;
                }
            }
        }

        match evaluate_reconciliation(inner.persisted.snapshot.as_ref(), &live_cfg, &live_btns) {
            ReconcileDecision::SeedCache => {
                inner.state.config = live_cfg;
                inner.state.buttons = live_btns;
                inner.pending_sync = false;
                inner.last_synced_at_ms = Some(now);
                inner.last_drift_fields.clear();
                Self::update_cache_from_current_state(inner, Some("seeded_from_mouse"));
                Self::rebuild_smart_status(inner);
                true
            }
            ReconcileDecision::InSync => {
                if let Some(ref snap) = inner.persisted.snapshot {
                    let mut merged = live_cfg;
                    // Preserve cached byte-55 and reserved firmware flags to prevent flicker
                    merged.wakeup_flag = snap.config.wakeup_flag;
                    merged.move_light_flag = snap.config.move_light_flag;
                    merged.highspeed_mode = snap.config.highspeed_mode;
                    inner.state.config = merged;
                    inner.state.buttons = snap.buttons.clone();
                } else {
                    inner.state.config = live_cfg;
                    inner.state.buttons = live_btns;
                }
                inner.pending_sync = false;
                inner.backoff.reset();
                if inner.last_synced_at_ms.is_none() {
                    inner.last_synced_at_ms = Some(now);
                }
                inner.last_event_reason = Some("in_sync".to_string());
                Self::rebuild_smart_status(inner);
                false
            }
            ReconcileDecision::AdoptDpiIndexOnly { new_dpi_index } => {
                if let Some(ref mut snap) = inner.persisted.snapshot {
                    snap.config.dpi_index = new_dpi_index;
                    snap.updated_at_ms = now;
                    inner.state.config = snap.config.clone();
                    inner.state.buttons = snap.buttons.clone();
                } else {
                    inner.state.config.dpi_index = new_dpi_index;
                }
                inner.pending_sync = false;
                inner.last_synced_at_ms = Some(now);
                inner.last_event_reason = Some("dpi_stage_adopted".to_string());
                inner.last_drift_fields.clear();
                inner.backoff.reset();
                let _ = Self::persist_smart_state(inner);
                Self::rebuild_smart_status(inner);
                true
            }
            ReconcileDecision::RestoreCacheToMouse { drifted_fields } => {
                if !inner
                    .backoff
                    .should_allow_resync(&live_cfg, &live_btns, now, force)
                {
                    if let Some(ref snap) = inner.persisted.snapshot {
                        inner.state.config = snap.config.clone();
                        inner.state.buttons = snap.buttons.clone();
                    }
                    Self::rebuild_smart_status(inner);
                    return false;
                }

                if let Some(snap) = inner.persisted.snapshot.clone() {
                    if Self::write_snapshot_to_device(inner, &snap.config, &snap.buttons).is_ok() {
                        inner.state.config = snap.config;
                        inner.state.buttons = snap.buttons;
                        inner.pending_sync = false;
                        inner.last_synced_at_ms = Some(now);
                        inner.auto_sync_count = inner.auto_sync_count.saturating_add(1);
                        inner.last_event_reason = Some(trigger_reason.to_string());
                        inner.last_drift_fields = drifted_fields;
                        inner.backoff.record_resync(&live_cfg, &live_btns, now);
                        Self::rebuild_smart_status(inner);
                        return true;
                    } else {
                        inner.pending_sync = true;
                        Self::rebuild_smart_status(inner);
                        return false;
                    }
                }
                Self::rebuild_smart_status(inner);
                false
            }
        }
    }

    fn connect_hardware_internal(
        inner: &mut ManagerInner,
        trigger_reason: &str,
    ) -> Result<(), String> {
        let (dev, vid) = Self::open_hardware_device()?;
        let connect_mode = if vid == VID_USB {
            "USB".to_string()
        } else {
            "2.4G".to_string()
        };

        let ver_resp = Self::query_packet(&dev, &encode_get_version(), 250)?;
        let firmware_version = decode_version(&ver_resp);

        let onl_resp = Self::query_packet(&dev, &encode_get_online(), 250)?;
        let online = decode_online(&onl_resp);

        let mut battery = BatteryInfo {
            battery_value: 0,
            charge_flag: 0,
        };
        for _ in 0..3 {
            let bat_resp = Self::query_packet(&dev, &encode_get_battery(), 280)?;
            let parsed = decode_battery(&bat_resp);
            if parsed.battery_value > 0 {
                battery = parsed;
                break;
            }
        }
        if battery.battery_value == 0 && inner.state.battery.battery_value > 0 {
            battery = inner.state.battery.clone();
        }

        let (live_cfg, live_btns) = if inner.persisted.settings.enabled {
            Self::read_verified_live_state(&dev)?
        } else {
            let keys_resp = Self::query_packet(&dev, &encode_get_keys(), 250)?;
            let cfg_resp = Self::query_packet(&dev, &encode_get_config(), 250)?;
            (Some(decode_config(&cfg_resp)), Some(decode_keys(&keys_resp)))
        };

        inner.demo_mode = false;
        inner.user_requested_demo = false;
        inner.cached_device = Some(dev);
        inner.state.connected = true;
        inner.state.demo_mode = false;
        inner.state.connect_mode = connect_mode;
        inner.state.online = online;
        inner.was_online = online;
        inner.consecutive_hid_errors = 0;
        inner.last_idle_check_ms = Some(now_unix_ms());
        if firmware_version != "0.0.0" {
            inner.state.firmware_version = firmware_version;
        }
        inner.state.battery = battery;

        if inner.persisted.settings.enabled {
            Self::reconcile_live_hardware(inner, live_cfg, live_btns, trigger_reason, true);
        } else {
            inner.state.config = live_cfg.unwrap_or_default();
            inner.state.buttons = live_btns.unwrap_or_else(default_buttons);
            Self::rebuild_smart_status(inner);
        }

        Ok(())
    }

    pub fn connect_initial(&self) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        if Self::connect_hardware_internal(&mut guard, "startup_restored").is_err() {
            guard.demo_mode = false;
            guard.user_requested_demo = false;
            guard.cached_device = None;
            guard.state.connected = false;
            guard.state.demo_mode = false;
            guard.state.online = false;
            guard.state.connect_mode = "Aguardando".to_string();
            if let Some(snap) = guard.persisted.snapshot.clone() {
                guard.state.config = snap.config;
                guard.state.buttons = snap.buttons;
            }
            Self::rebuild_smart_status(&mut guard);
        }
        Ok(guard.state.clone())
    }

    pub fn connect(&self, demo: bool) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;

        if demo {
            guard.demo_mode = true;
            guard.user_requested_demo = true;
            guard.cached_device = None;
            guard.state.connected = true;
            guard.state.demo_mode = true;
            guard.state.connect_mode = "2.4G (Simulado)".to_string();
            guard.state.online = true;
            guard.state.firmware_version = "1.0.2".to_string();
            guard.state.battery = BatteryInfo {
                battery_value: 85,
                charge_flag: 0,
            };
            guard.state.config = MouseConfig::default();
            guard.state.buttons = default_buttons();
            Self::rebuild_smart_status(&mut guard);
            return Ok(guard.state.clone());
        }

        Self::connect_hardware_internal(&mut guard, "startup_restored")?;
        Ok(guard.state.clone())
    }

    pub fn get_state(&self) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        if !guard.demo_mode {
            let inner: &mut ManagerInner = &mut guard;
            if let Some(ref dev) = inner.cached_device {
                let mut async_buf = [0u8; PACKET_LEN];
                // Strictly passive non-blocking read (zero outbound HID writes)
                for _ in 0..16 {
                    match dev.read_timeout(&mut async_buf, 0) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if let Some(evt) = crate::protocol::decode_async_event(&async_buf) {
                                match evt {
                                    crate::protocol::AsyncMouseEvent::Battery {
                                        battery,
                                        charge_flag,
                                    } => {
                                        if battery > 0 {
                                            inner.state.battery = BatteryInfo {
                                                battery_value: battery,
                                                charge_flag,
                                            };
                                        }
                                    }
                                    crate::protocol::AsyncMouseEvent::Status { dpi_index, .. } => {
                                        inner.state.config.dpi_index = dpi_index.min(
                                            inner.state.config.dpi_count.saturating_sub(1),
                                        );
                                    }
                                    crate::protocol::AsyncMouseEvent::Online { online } => {
                                        inner.state.online = online;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Self::rebuild_smart_status(&mut guard);
        Ok(guard.state.clone())
    }

    pub fn background_poll_tick(&self) -> Option<FullMouseState> {
        let mut guard = self.inner.lock().ok()?;
        if guard.user_requested_demo {
            return None;
        }

        let now_ms = now_unix_ms();
        guard.poll_tick = guard.poll_tick.saturating_add(1);

        // Attempt silent reconnection when mouse is not connected (throttled to every 5s)
        if !guard.state.connected || guard.cached_device.is_none() {
            if let Some(last_try) = guard.last_reconnect_attempt_ms {
                if now_ms.saturating_sub(last_try) < RECONNECT_SCAN_INTERVAL_MS {
                    return None;
                }
            }
            guard.last_reconnect_attempt_ms = Some(now_ms);
            let trigger = if guard.poll_tick == 1 {
                "startup_restored"
            } else {
                "reconnect_restored"
            };
            if Self::connect_hardware_internal(&mut guard, trigger).is_ok() {
                guard.last_idle_check_ms = Some(now_ms);
                return Some(guard.state.clone());
            }
            return None;
        }

        let prev_battery = guard.state.battery.clone();
        let prev_online = guard.state.online;
        let prev_dpi_index = guard.state.config.dpi_index;
        let prev_sync_count = guard.auto_sync_count;
        let prev_health = guard.state.smart_sync.health;
        let prev_cache_ts = guard.persisted.snapshot.as_ref().map(|s| s.updated_at_ms);

        let mut disconnected = false;
        let mut async_dpi_changed: Option<u8> = None;

        // 100% PASSIVE listening (matching official web driver): zero dev.write() during active use/gaming!
        {
            let inner: &mut ManagerInner = &mut guard;
            if let Some(ref dev) = inner.cached_device {
                let mut async_buf = [0u8; PACKET_LEN];
                for _ in 0..16 {
                    match dev.read_timeout(&mut async_buf, 0) {
                        Ok(0) => {
                            inner.consecutive_hid_errors = 0;
                            break;
                        }
                        Ok(_) => {
                            inner.consecutive_hid_errors = 0;
                            if let Some(evt) = crate::protocol::decode_async_event(&async_buf) {
                                match evt {
                                    crate::protocol::AsyncMouseEvent::Battery {
                                        battery,
                                        charge_flag,
                                    } => {
                                        if battery > 0 {
                                            inner.state.battery = BatteryInfo {
                                                battery_value: battery,
                                                charge_flag,
                                            };
                                        }
                                    }
                                    crate::protocol::AsyncMouseEvent::Status { dpi_index, .. } => {
                                        let clamped_idx = dpi_index.min(
                                            inner.state.config.dpi_count.saturating_sub(1),
                                        );
                                        inner.state.config.dpi_index = clamped_idx;
                                        async_dpi_changed = Some(clamped_idx);
                                    }
                                    crate::protocol::AsyncMouseEvent::Online { online } => {
                                        inner.state.online = online;
                                    }
                                }
                            }
                        }
                        Err(_) => {
                            inner.consecutive_hid_errors =
                                inner.consecutive_hid_errors.saturating_add(1);
                            if inner.consecutive_hid_errors >= 2 {
                                disconnected = true;
                            }
                            break;
                        }
                    }
                }
            }
        }

        if disconnected {
            guard.cached_device = None;
            guard.state.connected = false;
            guard.state.online = false;
            guard.state.connect_mode = "Aguardando".to_string();
            guard.was_online = false;
            guard.consecutive_hid_errors = 0;
            guard.backoff.reset();
            Self::rebuild_smart_status(&mut guard);
            return Some(guard.state.clone());
        }

        // Adopt physical DPI button change reported passively via async status event
        if let Some(new_idx) = async_dpi_changed {
            if guard.persisted.settings.enabled {
                let mut adopted = false;
                if let Some(ref mut snap) = guard.persisted.snapshot {
                    if snap.config.dpi_index != new_idx {
                        snap.config.dpi_index = new_idx;
                        snap.updated_at_ms = now_ms;
                        adopted = true;
                    }
                }
                if adopted {
                    guard.last_synced_at_ms = Some(now_ms);
                    guard.last_event_reason = Some("dpi_stage_adopted".to_string());
                    guard.last_drift_fields.clear();
                    let _ = Self::persist_smart_state(&guard);
                }
            }
        }

        let woke_up = !guard.was_online && guard.state.online;
        guard.was_online = guard.state.online;

        let mut reconciled = false;
        if guard.persisted.settings.enabled && guard.state.online {
            let was_pending = guard.pending_sync;
            let idle_ms = system_idle_ms();
            let idle_check_due = should_run_idle_drift_check(
                idle_ms,
                guard.last_idle_check_ms,
                now_ms,
                IDLE_CHECK_MIN_IDLE_MS,
                IDLE_CHECK_MIN_INTERVAL_MS,
            );

            // NEVER send HID queries while the user is actively moving/clicking/gaming!
            // Only query on: wake-from-sleep, queued offline edits, or deep user idle (>= 20s, max 1x/3min).
            if was_pending || woke_up || idle_check_due {
                if woke_up {
                    // Let 2.4G firmware finish waking up before querying
                    std::thread::sleep(Duration::from_millis(250));
                }

                let mut read_error = false;
                let (mut live_cfg, mut live_btns) = {
                    let inner: &mut ManagerInner = &mut guard;
                    if let Some(ref dev) = inner.cached_device {
                        if idle_check_due && !woke_up && !was_pending {
                            inner.last_idle_check_ms = Some(now_ms);
                            // Refresh battery only during user idle (never while gaming)
                            if let Ok(bat_resp) = Self::query_packet(dev, &encode_get_battery(), 200)
                            {
                                let parsed = decode_battery(&bat_resp);
                                if parsed.battery_value > 0 {
                                    inner.state.battery = parsed;
                                }
                            }
                            std::thread::sleep(Duration::from_millis(25));
                        }

                        match Self::read_verified_live_state(dev) {
                            Ok(pair) => pair,
                            Err(_) => {
                                read_error = true;
                                (None, None)
                            }
                        }
                    } else {
                        (None, None)
                    }
                };

                // Double-confirm before writing: if the first read says the mouse differs from cache,
                // wait 120ms and re-read strictly to guarantee it's a genuine difference and not a 2.4G glitch.
                if !read_error {
                    if let (Some(ref c1), Some(ref b1)) = (&live_cfg, &live_btns) {
                        let needs_write = matches!(
                            evaluate_reconciliation(guard.persisted.snapshot.as_ref(), c1, b1),
                            ReconcileDecision::RestoreCacheToMouse { .. }
                        );
                        if needs_write {
                            std::thread::sleep(Duration::from_millis(120));
                            // If this was a background idle check and user just grabbed the mouse, abort write!
                            if idle_check_due
                                && !woke_up
                                && !was_pending
                                && system_idle_ms() < IDLE_CONFIRM_MIN_IDLE_MS
                            {
                                live_cfg = None;
                                live_btns = None;
                            } else if let Some(ref dev) = guard.cached_device {
                                match Self::read_verified_live_state(dev) {
                                    Ok((Some(c2), Some(b2))) => {
                                        live_cfg = Some(c2);
                                        live_btns = Some(b2);
                                    }
                                    Ok(_) => {
                                        live_cfg = None;
                                        live_btns = None;
                                    }
                                    Err(_) => {
                                        read_error = true;
                                        live_cfg = None;
                                        live_btns = None;
                                    }
                                }
                            }
                        }
                    }
                }

                if read_error {
                    guard.consecutive_hid_errors =
                        guard.consecutive_hid_errors.saturating_add(1);
                    if guard.consecutive_hid_errors >= 2 {
                        guard.cached_device = None;
                        guard.state.connected = false;
                        guard.state.online = false;
                        guard.state.connect_mode = "Aguardando".to_string();
                        guard.was_online = false;
                        guard.consecutive_hid_errors = 0;
                        guard.backoff.reset();
                        Self::rebuild_smart_status(&mut guard);
                        return Some(guard.state.clone());
                    }
                    return None;
                }

                let trigger = if woke_up {
                    "wakeup_restored"
                } else if was_pending {
                    "reconnect_restored"
                } else {
                    "drift_restored"
                };

                reconciled = Self::reconcile_live_hardware(
                    &mut guard,
                    live_cfg,
                    live_btns,
                    trigger,
                    woke_up,
                );
            }
        }

        Self::rebuild_smart_status(&mut guard);

        let changed = reconciled
            || guard.state.battery != prev_battery
            || guard.state.online != prev_online
            || guard.state.config.dpi_index != prev_dpi_index
            || guard.auto_sync_count != prev_sync_count
            || guard.state.smart_sync.health != prev_health
            || guard.persisted.snapshot.as_ref().map(|s| s.updated_at_ms) != prev_cache_ts;

        if changed {
            Some(guard.state.clone())
        } else {
            None
        }
    }

    pub fn save_config(&self, mut config: MouseConfig) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        sanitize_config(&mut config);

        let pkt = encode_set_config(&config);
        match Self::write_fast(&mut guard, &pkt) {
            Ok(()) => {
                guard.state.config = config;
                if !guard.demo_mode {
                    guard.pending_sync = false;
                    Self::update_cache_from_current_state(&mut guard, None);
                }
                Self::rebuild_smart_status(&mut guard);
                Ok(guard.state.clone())
            }
            Err(err) => {
                if !guard.demo_mode && guard.persisted.settings.enabled {
                    guard.cached_device = None;
                    guard.state.connected = false;
                    guard.state.online = false;
                    guard.state.connect_mode = "Aguardando".to_string();
                    guard.state.config = config;
                    guard.pending_sync = true;
                    Self::update_cache_from_current_state(&mut guard, Some("cached_offline"));
                    Self::rebuild_smart_status(&mut guard);
                    Ok(guard.state.clone())
                } else {
                    Err(err)
                }
            }
        }
    }

    pub fn set_light_mode(&self, mode: u8) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        let clamped = mode.min(6);

        let pkt = encode_set_light_mode(clamped);
        match Self::write_fast(&mut guard, &pkt) {
            Ok(()) => {
                guard.state.config.light_mode = clamped;
                let cfg_pkt = encode_set_config(&guard.state.config);
                let _ = Self::write_fast(&mut guard, &cfg_pkt);
                if !guard.demo_mode {
                    guard.pending_sync = false;
                    Self::update_cache_from_current_state(&mut guard, None);
                }
                Self::rebuild_smart_status(&mut guard);
                Ok(guard.state.clone())
            }
            Err(err) => {
                if !guard.demo_mode && guard.persisted.settings.enabled {
                    guard.cached_device = None;
                    guard.state.connected = false;
                    guard.state.online = false;
                    guard.state.connect_mode = "Aguardando".to_string();
                    guard.state.config.light_mode = clamped;
                    guard.pending_sync = true;
                    Self::update_cache_from_current_state(&mut guard, Some("cached_offline"));
                    Self::rebuild_smart_status(&mut guard);
                    Ok(guard.state.clone())
                } else {
                    Err(err)
                }
            }
        }
    }

    pub fn save_buttons(&self, mut buttons: Vec<ButtonAssignment>) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        let defaults = default_buttons();
        if buttons.len() < 6 {
            buttons = defaults;
        } else {
            if buttons[0].r#type == 32 && buttons[0].code1 == 0 {
                buttons[0] = defaults[0].clone();
            }
            for (i, b) in buttons.iter_mut().take(6).enumerate() {
                b.index = i;
                if b.name.trim().is_empty() {
                    b.name = button_label_from_codes(b.r#type, b.code1, b.code2, b.code3);
                }
            }
        }
        let clean: Vec<ButtonAssignment> = buttons.into_iter().take(6).collect();

        let pkt = encode_set_keys(&clean);
        match Self::write_fast(&mut guard, &pkt) {
            Ok(()) => {
                guard.state.buttons = clean;
                if !guard.demo_mode {
                    guard.pending_sync = false;
                    Self::update_cache_from_current_state(&mut guard, None);
                }
                Self::rebuild_smart_status(&mut guard);
                Ok(guard.state.clone())
            }
            Err(err) => {
                if !guard.demo_mode && guard.persisted.settings.enabled {
                    guard.cached_device = None;
                    guard.state.connected = false;
                    guard.state.online = false;
                    guard.state.connect_mode = "Aguardando".to_string();
                    guard.state.buttons = clean;
                    guard.pending_sync = true;
                    Self::update_cache_from_current_state(&mut guard, Some("cached_offline"));
                    Self::rebuild_smart_status(&mut guard);
                    Ok(guard.state.clone())
                } else {
                    Err(err)
                }
            }
        }
    }

    pub fn reset_buttons(&self) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;

        let pkt = encode_reset_keys();
        match Self::write_fast(&mut guard, &pkt) {
            Ok(()) => {
                guard.state.buttons = default_buttons();
                if !guard.demo_mode {
                    guard.pending_sync = false;
                    Self::update_cache_from_current_state(&mut guard, None);
                }
                Self::rebuild_smart_status(&mut guard);
                Ok(guard.state.clone())
            }
            Err(err) => {
                if !guard.demo_mode && guard.persisted.settings.enabled {
                    guard.cached_device = None;
                    guard.state.connected = false;
                    guard.state.online = false;
                    guard.state.connect_mode = "Aguardando".to_string();
                    guard.state.buttons = default_buttons();
                    guard.pending_sync = true;
                    Self::update_cache_from_current_state(&mut guard, Some("cached_offline"));
                    Self::rebuild_smart_status(&mut guard);
                    Ok(guard.state.clone())
                } else {
                    Err(err)
                }
            }
        }
    }

    pub fn restore_factory(&self) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        let factory_cfg = MouseConfig {
            light_mode: 0,
            ..MouseConfig::default()
        };

        let write_result = (|| -> Result<(), String> {
            Self::write_fast(&mut guard, &encode_reset_keys())?;
            Self::write_fast(&mut guard, &encode_set_config(&factory_cfg))?;
            Self::write_fast(&mut guard, &encode_set_light_mode(factory_cfg.light_mode))?;
            Ok(())
        })();

        match write_result {
            Ok(()) => {
                guard.state.config = factory_cfg;
                guard.state.buttons = default_buttons();
                if !guard.demo_mode {
                    guard.pending_sync = false;
                    Self::update_cache_from_current_state(&mut guard, None);
                }
                Self::rebuild_smart_status(&mut guard);
                Ok(guard.state.clone())
            }
            Err(err) => {
                if !guard.demo_mode && guard.persisted.settings.enabled {
                    guard.cached_device = None;
                    guard.state.connected = false;
                    guard.state.online = false;
                    guard.state.connect_mode = "Aguardando".to_string();
                    guard.state.config = factory_cfg;
                    guard.state.buttons = default_buttons();
                    guard.pending_sync = true;
                    Self::update_cache_from_current_state(&mut guard, Some("cached_offline"));
                    Self::rebuild_smart_status(&mut guard);
                    Ok(guard.state.clone())
                } else {
                    Err(err)
                }
            }
        }
    }

    pub fn apply_backup(
        &self,
        config: MouseConfig,
        buttons: Vec<ButtonAssignment>,
    ) -> Result<FullMouseState, String> {
        let _ = self.save_config(config.clone())?;
        let _ = self.set_light_mode(config.light_mode)?;
        self.save_buttons(buttons)
    }

    pub fn update_smart_settings(
        &self,
        enabled: Option<bool>,
        minimize_to_tray: Option<bool>,
        start_with_windows: Option<bool>,
    ) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        let was_enabled = guard.persisted.settings.enabled;

        if let Some(autostart_val) = start_with_windows {
            autostart::set_autostart_enabled(autostart_val)?;
            guard.persisted.settings.start_with_windows = autostart_val;
            if autostart_val {
                guard.persisted.settings.minimize_to_tray = true;
            }
        }

        if let Some(tray_val) = minimize_to_tray {
            guard.persisted.settings.minimize_to_tray = tray_val;
            // Disabling tray also disables autostart minimized so behavior stays consistent
            if !tray_val && guard.persisted.settings.start_with_windows {
                let _ = autostart::set_autostart_enabled(false);
                guard.persisted.settings.start_with_windows = false;
            }
        }

        if let Some(en) = enabled {
            guard.persisted.settings.enabled = en;
            if !en {
                guard.pending_sync = false;
                guard.last_event_reason = Some("smart_disabled".to_string());
            }
        }

        Self::persist_smart_state(&guard)?;

        // When turning Smart Mode ON while connected to a real mouse, reconcile immediately
        if !was_enabled && guard.persisted.settings.enabled && !guard.demo_mode && guard.state.connected
        {
            let (live_cfg, live_btns) = if let Some(ref dev) = guard.cached_device {
                let cfg_pkt = Self::query_packet(dev, &encode_get_config(), 250).ok();
                let keys_pkt = Self::query_packet(dev, &encode_get_keys(), 250).ok();
                (
                    cfg_pkt.as_ref().and_then(|p| try_decode_config(p)),
                    keys_pkt.as_ref().and_then(|p| try_decode_keys(p)),
                )
            } else {
                (None, None)
            };
            Self::reconcile_live_hardware(&mut guard, live_cfg, live_btns, "manual_sync", true);
        } else {
            Self::rebuild_smart_status(&mut guard);
        }

        Ok(guard.state.clone())
    }

    pub fn force_sync_cache_to_mouse(&self) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        if guard.demo_mode {
            return Err("Sincronizacao inteligente indisponivel no Modo Simulacao.".to_string());
        }
        let Some(snap) = guard.persisted.snapshot.clone() else {
            return Err("Ainda nao existe cache salvo para sincronizar.".to_string());
        };

        Self::write_snapshot_to_device(&mut guard, &snap.config, &snap.buttons)?;
        let now = now_unix_ms();
        guard.state.config = snap.config;
        guard.state.buttons = snap.buttons;
        guard.pending_sync = false;
        guard.last_synced_at_ms = Some(now);
        guard.last_event_reason = Some("manual_sync".to_string());
        guard.last_drift_fields.clear();
        guard.backoff.reset();
        Self::rebuild_smart_status(&mut guard);
        Ok(guard.state.clone())
    }

    pub fn capture_mouse_to_cache(&self) -> Result<FullMouseState, String> {
        let mut guard = self.inner.lock().map_err(|_| "Mutex lock error".to_string())?;
        if guard.demo_mode {
            return Err("Captura de hardware indisponivel no Modo Simulacao.".to_string());
        }
        if guard.cached_device.is_none() {
            let (dev, vid) = Self::open_hardware_device()?;
            guard.state.connect_mode = if vid == VID_USB {
                "USB".to_string()
            } else {
                "2.4G".to_string()
            };
            guard.state.connected = true;
            guard.state.demo_mode = false;
            guard.user_requested_demo = false;
            guard.cached_device = Some(dev);
        }

        let (live_cfg, live_btns) = if let Some(ref dev) = guard.cached_device {
            let cfg_pkt = Self::query_packet(dev, &encode_get_config(), 250)?;
            let keys_pkt = Self::query_packet(dev, &encode_get_keys(), 250)?;
            (try_decode_config(&cfg_pkt), try_decode_keys(&keys_pkt))
        } else {
            return Err("Mouse nao conectado.".to_string());
        };

        let (Some(cfg), Some(btns)) = (live_cfg, live_btns) else {
            return Err(
                "Nao foi possivel ler a memoria do mouse (verifique se esta acordado).".to_string(),
            );
        };

        let now = now_unix_ms();
        guard.state.config = cfg.clone();
        guard.state.buttons = btns.clone();
        guard.persisted.snapshot = Some(CachedMouseSnapshot {
            config: cfg,
            buttons: btns,
            firmware_version: if guard.state.firmware_version != "0.0.0" {
                Some(guard.state.firmware_version.clone())
            } else {
                None
            },
            updated_at_ms: now,
        });
        guard.pending_sync = false;
        guard.last_synced_at_ms = Some(now);
        guard.last_event_reason = Some("captured_from_mouse".to_string());
        guard.last_drift_fields.clear();
        guard.backoff.reset();
        Self::persist_smart_state(&guard)?;
        Self::rebuild_smart_status(&mut guard);
        Ok(guard.state.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SENSOR_FLAG_MOTION_SYNC;
    use std::env;
    use std::fs;
    use std::path::PathBuf;

    fn temp_store_path(name: &str) -> PathBuf {
        let mut dir = env::temp_dir();
        dir.push(format!(
            "ksnake_x11_mgr_test_{}_{}.json",
            name,
            std::process::id()
        ));
        let _ = fs::remove_file(&dir);
        dir
    }

    #[test]
    fn test_demo_mode_full_lifecycle_and_backup_restore() {
        let mgr = HidConnectionManager::new();
        let st = mgr.connect(true).expect("demo connect should succeed");
        assert!(st.connected);
        assert!(st.demo_mode);
        assert_eq!(st.buttons.len(), 6);
        assert_eq!(st.smart_sync.health, SmartSyncHealth::SimulationPaused);

        let mut new_cfg = st.config.clone();
        new_cfg.dpi1_value = 1600;
        new_cfg.lod_value = 2;
        new_cfg.sensor_flag = SENSOR_FLAG_MOTION_SYNC;
        let updated = mgr
            .save_config(new_cfg.clone())
            .expect("save_config should succeed");
        assert_eq!(updated.config.dpi1_value, 1600);
        assert_eq!(updated.config.lod_value, 2);

        let factory = mgr
            .restore_factory()
            .expect("restore_factory should succeed");
        assert_eq!(factory.config.dpi1_value, 800);
        assert_eq!(factory.config.light_mode, 0);

        let restored = mgr
            .apply_backup(new_cfg.clone(), st.buttons.clone())
            .expect("apply_backup should succeed");
        assert_eq!(restored.config.dpi1_value, 1600);
        assert_eq!(restored.config.lod_value, 2);
    }

    #[test]
    fn test_demo_mode_does_not_overwrite_persisted_smart_cache() {
        let path = temp_store_path("demo_isolation");
        let store = SmartStateStore::new(path.clone());

        let mut saved_cfg = MouseConfig::default();
        saved_cfg.dpi1_value = 2400;
        let persisted = SmartSyncPersistedState {
            schema_version: 1,
            settings: crate::smart_sync::SmartSyncSettings::default(),
            snapshot: Some(CachedMouseSnapshot {
                config: saved_cfg,
                buttons: default_buttons(),
                firmware_version: Some("1.0.2".to_string()),
                updated_at_ms: 1_700_000_000_000,
            }),
        };
        store.save(&persisted).expect("seed store");

        let mgr = HidConnectionManager::new();
        mgr.init_storage(store.clone());

        let st = mgr.connect(true).expect("demo mode connect");
        assert!(st.demo_mode);

        let mut demo_cfg = st.config.clone();
        demo_cfg.dpi1_value = 9900;
        let _ = mgr.save_config(demo_cfg).expect("demo save");

        let reloaded = store.load().expect("reload store");
        assert_eq!(
            reloaded.snapshot.expect("snapshot preserved").config.dpi1_value,
            2400
        );

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_smart_settings_toggle_and_persistence() {
        let path = temp_store_path("settings_toggle");
        let store = SmartStateStore::new(path.clone());
        let mgr = HidConnectionManager::new();
        mgr.init_storage(store.clone());

        let st = mgr
            .update_smart_settings(Some(false), Some(true), None)
            .expect("update settings");
        assert!(!st.smart_sync.enabled);
        assert!(st.smart_sync.minimize_to_tray);
        assert_eq!(st.smart_sync.health, SmartSyncHealth::Disabled);

        let reloaded = store.load().expect("reload persisted settings");
        assert!(!reloaded.settings.enabled);
        assert!(reloaded.settings.minimize_to_tray);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_transient_unreadable_packet_does_not_arm_pending_sync_loop() {
        let mgr = HidConnectionManager::new();
        {
            let mut guard = mgr.inner.lock().unwrap();
            let mut cfg = MouseConfig::default();
            cfg.dpi1_value = 1600;
            guard.state.connected = true;
            guard.state.online = true;
            guard.persisted.snapshot = Some(CachedMouseSnapshot {
                config: cfg.clone(),
                buttons: default_buttons(),
                firmware_version: Some("2.1.7".to_string()),
                updated_at_ms: 1_700_000_000_000,
            });

            // Simulate a transient wireless read timeout (None)
            let changed = HidConnectionManager::reconcile_live_hardware(
                &mut guard,
                None,
                None,
                "drift_restored",
                false,
            );
            assert!(!changed);
            assert!(
                !guard.pending_sync,
                "transient read timeout must never set pending_sync"
            );
            assert_eq!(guard.auto_sync_count, 0);

            // Next tick returns matching live state -> must stay InSync with 0 restores
            let changed2 = HidConnectionManager::reconcile_live_hardware(
                &mut guard,
                Some(cfg.clone()),
                Some(default_buttons()),
                "drift_restored",
                false,
            );
            assert!(!changed2);
            assert_eq!(guard.auto_sync_count, 0);
            assert_eq!(guard.state.smart_sync.health, SmartSyncHealth::Synced);

            // Even if pending_sync was set from an offline edit, matching live hardware clears it without rewriting
            guard.pending_sync = true;
            let changed3 = HidConnectionManager::reconcile_live_hardware(
                &mut guard,
                Some(cfg),
                Some(default_buttons()),
                "reconnect_restored",
                false,
            );
            assert!(!changed3);
            assert!(!guard.pending_sync);
            assert_eq!(guard.auto_sync_count, 0);
        }
    }
}
