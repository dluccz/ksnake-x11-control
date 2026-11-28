use crate::protocol::{button_label_from_codes, default_buttons, ButtonAssignment, MouseConfig};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SMART_STATE_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_POLL_INTERVAL_SECS: u64 = 5;
const MAX_CONSECUTIVE_IDENTICAL_DRIFTS: u8 = 2;

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedMouseSnapshot {
    pub config: MouseConfig,
    pub buttons: Vec<ButtonAssignment>,
    pub firmware_version: Option<String>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SmartSyncSettings {
    pub enabled: bool,
    pub minimize_to_tray: bool,
    pub start_with_windows: bool,
    pub poll_interval_secs: u64,
}

impl Default for SmartSyncSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            minimize_to_tray: false,
            start_with_windows: false,
            poll_interval_secs: DEFAULT_POLL_INTERVAL_SECS,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SmartSyncPersistedState {
    pub schema_version: u32,
    pub settings: SmartSyncSettings,
    pub snapshot: Option<CachedMouseSnapshot>,
}

impl Default for SmartSyncPersistedState {
    fn default() -> Self {
        Self {
            schema_version: SMART_STATE_SCHEMA_VERSION,
            settings: SmartSyncSettings::default(),
            snapshot: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SmartSyncHealth {
    Disabled,
    WaitingForDevice,
    Uninitialized,
    Synced,
    RestoredFromCache,
    PendingSync,
    SimulationPaused,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SmartSyncStatus {
    pub enabled: bool,
    pub minimize_to_tray: bool,
    pub start_with_windows: bool,
    pub has_cache: bool,
    pub pending_sync: bool,
    pub health: SmartSyncHealth,
    pub cache_updated_at_ms: Option<u64>,
    pub last_synced_at_ms: Option<u64>,
    pub last_event_reason: Option<String>,
    pub auto_sync_count: u32,
    pub last_drift_fields: Vec<String>,
}

impl Default for SmartSyncStatus {
    fn default() -> Self {
        Self {
            enabled: true,
            minimize_to_tray: false,
            start_with_windows: false,
            has_cache: false,
            pending_sync: false,
            health: SmartSyncHealth::WaitingForDevice,
            cache_updated_at_ms: None,
            last_synced_at_ms: None,
            last_event_reason: None,
            auto_sync_count: 0,
            last_drift_fields: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileDecision {
    SeedCache,
    InSync,
    AdoptDpiIndexOnly { new_dpi_index: u8 },
    RestoreCacheToMouse { drifted_fields: Vec<String> },
}

pub fn sanitize_config(cfg: &mut MouseConfig) {
    cfg.light_mode = cfg.light_mode.min(6);
    cfg.report_rate = cfg.report_rate.min(3);
    cfg.dpi_count = cfg.dpi_count.clamp(1, 6);
    cfg.dpi_flag = cfg.dpi_count;
    cfg.dpi_index = cfg.dpi_index.min(cfg.dpi_count.saturating_sub(1));
    cfg.dpi1_value = cfg.dpi1_value.clamp(200, 12000);
    cfg.dpi2_value = cfg.dpi2_value.clamp(200, 12000);
    cfg.dpi3_value = cfg.dpi3_value.clamp(200, 12000);
    cfg.dpi4_value = cfg.dpi4_value.clamp(200, 12000);
    cfg.dpi5_value = cfg.dpi5_value.clamp(200, 12000);
    cfg.dpi6_value = cfg.dpi6_value.clamp(200, 12000);
    cfg.scroll_flag = cfg.scroll_flag.min(1);
    cfg.lod_value = cfg.lod_value.clamp(1, 2);
    cfg.key_respond = cfg.key_respond.clamp(1, 30);
    cfg.sleep_light = if cfg.sleep_light == 0 {
        10
    } else {
        cfg.sleep_light.clamp(1, 60)
    };
    cfg.wakeup_flag = cfg.wakeup_flag.min(1);
    cfg.move_light_flag = cfg.move_light_flag.min(1);
}

pub fn sanitize_buttons(buttons: &[ButtonAssignment]) -> Vec<ButtonAssignment> {
    let defaults = default_buttons();
    let mut normalized = Vec::with_capacity(6);
    for i in 0..6 {
        if let Some(existing) = buttons.get(i) {
            if i == 0 && existing.r#type == 32 && existing.code1 == 0 {
                normalized.push(defaults[0].clone());
            } else {
                let safe_type = if existing.r#type == 64 {
                    16
                } else {
                    existing.r#type
                };
                let label = if existing.name.trim().is_empty() {
                    button_label_from_codes(
                        safe_type,
                        existing.code1,
                        existing.code2,
                        existing.code3,
                    )
                } else {
                    existing.name.clone()
                };
                normalized.push(ButtonAssignment {
                    index: i,
                    name: label,
                    r#type: safe_type,
                    code1: existing.code1,
                    code2: existing.code2,
                    code3: existing.code3,
                });
            }
        } else {
            normalized.push(defaults[i].clone());
        }
    }
    normalized
}

fn normalized_button_codes(buttons: &[ButtonAssignment]) -> [(u8, u8, u8, u8); 6] {
    let clean = sanitize_buttons(buttons);
    let mut out = [(0u8, 0u8, 0u8, 0u8); 6];
    for (i, b) in clean.iter().take(6).enumerate() {
        let t = if b.r#type == 64 { 16 } else { b.r#type };
        // Firmware 2.1.7 represents DPI Cycle as (240, 1, 1, 0) while defaults use (33, 85, 0, 0)
        if (t, b.code1, b.code2, b.code3) == (240, 1, 1, 0) {
            out[i] = (33, 85, 0, 0);
        } else {
            out[i] = (t, b.code1, b.code2, b.code3);
        }
    }
    out
}

pub fn detect_drift_fields(
    cached_cfg: &MouseConfig,
    cached_buttons: &[ButtonAssignment],
    live_cfg: &MouseConfig,
    live_buttons: &[ButtonAssignment],
) -> Vec<String> {
    let mut fields = Vec::new();

    if cached_cfg.dpi_count != live_cfg.dpi_count
        || cached_cfg.dpi1_value != live_cfg.dpi1_value
        || cached_cfg.dpi2_value != live_cfg.dpi2_value
        || cached_cfg.dpi3_value != live_cfg.dpi3_value
        || cached_cfg.dpi4_value != live_cfg.dpi4_value
        || cached_cfg.dpi5_value != live_cfg.dpi5_value
        || cached_cfg.dpi6_value != live_cfg.dpi6_value
    {
        fields.push("dpi".to_string());
    }
    if cached_cfg.report_rate != live_cfg.report_rate {
        fields.push("report_rate".to_string());
    }
    if cached_cfg.lod_value != live_cfg.lod_value {
        fields.push("lod".to_string());
    }
    if cached_cfg.sensor_flag != live_cfg.sensor_flag {
        fields.push("sensor".to_string());
    }
    if cached_cfg.key_respond != live_cfg.key_respond {
        fields.push("debounce".to_string());
    }
    if cached_cfg.scroll_flag != live_cfg.scroll_flag {
        fields.push("scroll".to_string());
    }
    if cached_cfg.sleep_light != live_cfg.sleep_light {
        fields.push("sleep".to_string());
    }
    if cached_cfg.light_mode != live_cfg.light_mode {
        fields.push("rgb".to_string());
    }
    if normalized_button_codes(cached_buttons) != normalized_button_codes(live_buttons) {
        fields.push("buttons".to_string());
    }

    fields
}

pub fn evaluate_reconciliation(
    cached: Option<&CachedMouseSnapshot>,
    live_cfg: &MouseConfig,
    live_buttons: &[ButtonAssignment],
) -> ReconcileDecision {
    let Some(snapshot) = cached else {
        return ReconcileDecision::SeedCache;
    };

    let drifted_fields = detect_drift_fields(
        &snapshot.config,
        &snapshot.buttons,
        live_cfg,
        live_buttons,
    );

    if !drifted_fields.is_empty() {
        return ReconcileDecision::RestoreCacheToMouse { drifted_fields };
    }

    let max_idx = snapshot.config.dpi_count.saturating_sub(1);
    let live_idx = live_cfg.dpi_index.min(max_idx);
    let cached_idx = snapshot.config.dpi_index.min(max_idx);
    if live_idx != cached_idx {
        return ReconcileDecision::AdoptDpiIndexOnly {
            new_dpi_index: live_idx,
        };
    }

    ReconcileDecision::InSync
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HardwareSignature {
    dpi_count: u8,
    dpis: [u16; 6],
    report_rate: u8,
    lod_value: u8,
    sensor_flag: u8,
    key_respond: u8,
    scroll_flag: u8,
    sleep_light: u8,
    light_mode: u8,
    buttons: [(u8, u8, u8, u8); 6],
}

impl HardwareSignature {
    fn from_live(cfg: &MouseConfig, buttons: &[ButtonAssignment]) -> Self {
        Self {
            dpi_count: cfg.dpi_count,
            dpis: [
                cfg.dpi1_value,
                cfg.dpi2_value,
                cfg.dpi3_value,
                cfg.dpi4_value,
                cfg.dpi5_value,
                cfg.dpi6_value,
            ],
            report_rate: cfg.report_rate,
            lod_value: cfg.lod_value,
            sensor_flag: cfg.sensor_flag,
            key_respond: cfg.key_respond,
            scroll_flag: cfg.scroll_flag,
            sleep_light: cfg.sleep_light,
            light_mode: cfg.light_mode,
            buttons: normalized_button_codes(buttons),
        }
    }
}

#[derive(Debug, Default)]
pub struct DriftBackoffTracker {
    last_signature: Option<HardwareSignature>,
    consecutive_count: u8,
}

impl DriftBackoffTracker {
    pub fn should_allow_resync(
        &self,
        live_cfg: &MouseConfig,
        live_buttons: &[ButtonAssignment],
        _now_ms: u64,
        force: bool,
    ) -> bool {
        if force {
            return true;
        }
        let sig = HardwareSignature::from_live(live_cfg, live_buttons);
        if self.last_signature.as_ref() == Some(&sig)
            && self.consecutive_count >= MAX_CONSECUTIVE_IDENTICAL_DRIFTS
        {
            // Stop retrying only if the exact same hardware state refused to change
            // after consecutive writes (avoids infinite loops without delaying real resets).
            return false;
        }
        true
    }

    pub fn record_resync(
        &mut self,
        live_cfg: &MouseConfig,
        live_buttons: &[ButtonAssignment],
        _now_ms: u64,
    ) {
        let sig = HardwareSignature::from_live(live_cfg, live_buttons);
        if self.last_signature.as_ref() == Some(&sig) {
            self.consecutive_count = self.consecutive_count.saturating_add(1);
        } else {
            self.last_signature = Some(sig);
            self.consecutive_count = 1;
        }
    }

    pub fn reset(&mut self) {
        self.last_signature = None;
        self.consecutive_count = 0;
    }
}

#[derive(Debug, Clone)]
pub struct SmartStateStore {
    pub file_path: PathBuf,
}

impl SmartStateStore {
    pub fn new(file_path: PathBuf) -> Self {
        Self { file_path }
    }

    pub fn load(&self) -> Result<SmartSyncPersistedState, String> {
        if !self.file_path.exists() {
            return Ok(SmartSyncPersistedState::default());
        }
        let raw = fs::read_to_string(&self.file_path)
            .map_err(|e| format!("Falha ao ler cache do Modo Inteligente: {}", e))?;
        if raw.trim().is_empty() {
            return Ok(SmartSyncPersistedState::default());
        }
        let mut parsed: SmartSyncPersistedState = serde_json::from_str(&raw)
            .map_err(|e| format!("Cache do Modo Inteligente invalido: {}", e))?;
        if parsed.schema_version != SMART_STATE_SCHEMA_VERSION {
            return Err(format!(
                "Versao de schema do cache incompativel: esperado {}, recebido {}",
                SMART_STATE_SCHEMA_VERSION, parsed.schema_version
            ));
        }
        parsed.settings.poll_interval_secs = parsed.settings.poll_interval_secs.clamp(3, 60);
        if let Some(ref mut snap) = parsed.snapshot {
            sanitize_config(&mut snap.config);
            snap.buttons = sanitize_buttons(&snap.buttons);
        }
        Ok(parsed)
    }

    pub fn save(&self, state: &SmartSyncPersistedState) -> Result<(), String> {
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar pasta do cache inteligente: {}", e))?;
        }
        let mut clean = state.clone();
        clean.schema_version = SMART_STATE_SCHEMA_VERSION;
        clean.settings.poll_interval_secs = clean.settings.poll_interval_secs.clamp(3, 60);
        if let Some(ref mut snap) = clean.snapshot {
            sanitize_config(&mut snap.config);
            snap.buttons = sanitize_buttons(&snap.buttons);
        }
        let json = serde_json::to_string_pretty(&clean)
            .map_err(|e| format!("Falha ao serializar cache inteligente: {}", e))?;

        let tmp_path = self.file_path.with_extension("json.tmp");
        fs::write(&tmp_path, &json)
            .map_err(|e| format!("Falha ao gravar arquivo temporario do cache: {}", e))?;

        if fs::rename(&tmp_path, &self.file_path).is_err() {
            fs::write(&self.file_path, &json)
                .map_err(|e| format!("Falha ao persistir cache inteligente: {}", e))?;
            let _ = fs::remove_file(&tmp_path);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{SENSOR_FLAG_MOTION_SYNC, SENSOR_FLAG_RIPPLE_CONTROL};
    use std::env;

    fn temp_smart_path(name: &str) -> PathBuf {
        let mut p = env::temp_dir();
        p.push(format!(
            "ksnake_x11_smart_test_{}_{}.json",
            name,
            std::process::id()
        ));
        let _ = fs::remove_file(&p);
        let _ = fs::remove_file(p.with_extension("json.tmp"));
        p
    }

    fn make_snapshot(cfg: MouseConfig, buttons: Vec<ButtonAssignment>) -> CachedMouseSnapshot {
        CachedMouseSnapshot {
            config: cfg,
            buttons,
            firmware_version: Some("1.0.2".to_string()),
            updated_at_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn test_store_roundtrip_and_sanitization() {
        let path = temp_smart_path("roundtrip");
        let store = SmartStateStore::new(path.clone());

        let initial = store.load().expect("missing file should return default");
        assert!(initial.settings.enabled);
        assert!(!initial.settings.minimize_to_tray);
        assert!(initial.snapshot.is_none());

        let mut cfg = MouseConfig::default();
        cfg.dpi1_value = 50000;
        cfg.lod_value = 7;
        cfg.dpi_index = 9;
        let state = SmartSyncPersistedState {
            schema_version: SMART_STATE_SCHEMA_VERSION,
            settings: SmartSyncSettings {
                enabled: true,
                minimize_to_tray: true,
                start_with_windows: false,
                poll_interval_secs: 1,
            },
            snapshot: Some(make_snapshot(cfg, vec![])),
        };
        store.save(&state).expect("should save atomically");

        let loaded = store.load().expect("should load saved state");
        assert!(loaded.settings.minimize_to_tray);
        assert_eq!(loaded.settings.poll_interval_secs, 3);
        let snap = loaded.snapshot.expect("snapshot should exist");
        assert_eq!(snap.config.dpi1_value, 12000);
        assert_eq!(snap.config.lod_value, 2);
        assert_eq!(snap.config.dpi_index, 4);
        assert_eq!(snap.buttons.len(), 6);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_reconciliation_seeds_when_no_cache() {
        let live_cfg = MouseConfig::default();
        let live_btns = default_buttons();
        assert_eq!(
            evaluate_reconciliation(None, &live_cfg, &live_btns),
            ReconcileDecision::SeedCache
        );
    }

    #[test]
    fn test_reconciliation_in_sync_even_when_button_names_aliases_or_reserved_flags_differ() {
        let mut cached_cfg = MouseConfig::default();
        cached_cfg.dpi1_value = 1600;
        cached_cfg.wakeup_flag = 1;
        cached_cfg.move_light_flag = 0;
        cached_cfg.highspeed_mode = 0;

        let mut live_cfg = cached_cfg.clone();
        live_cfg.wakeup_flag = 0;
        live_cfg.move_light_flag = 1;
        live_cfg.highspeed_mode = 255;

        let cached_btns = default_buttons(); // button 5 is (33, 85, 0, 0)
        let mut live_btns = default_buttons();
        live_btns[3].name = "Back".to_string(); // Different label, identical HID codes
        live_btns[5].r#type = 240; // Firmware 2.1.7 DPI Cycle alias
        live_btns[5].code1 = 1;
        live_btns[5].code2 = 1;
        live_btns[5].code3 = 0;

        let snap = make_snapshot(cached_cfg, cached_btns);
        assert_eq!(
            evaluate_reconciliation(Some(&snap), &live_cfg, &live_btns),
            ReconcileDecision::InSync
        );
    }

    #[test]
    fn test_reconciliation_adopts_physical_dpi_button_change() {
        let mut cached_cfg = MouseConfig::default();
        cached_cfg.dpi_count = 4;
        cached_cfg.dpi_index = 1;
        cached_cfg.dpi1_value = 800;
        cached_cfg.dpi2_value = 1600;
        let cached_btns = default_buttons();

        let mut live_cfg = cached_cfg.clone();
        live_cfg.dpi_index = 3; // User pressed physical DPI cycle button

        let snap = make_snapshot(cached_cfg, cached_btns.clone());
        assert_eq!(
            evaluate_reconciliation(Some(&snap), &live_cfg, &cached_btns),
            ReconcileDecision::AdoptDpiIndexOnly { new_dpi_index: 3 }
        );
    }

    #[test]
    fn test_reconciliation_detects_firmware_reset_drift() {
        let mut cached_cfg = MouseConfig::default();
        cached_cfg.dpi1_value = 1600;
        cached_cfg.report_rate = 3;
        cached_cfg.lod_value = 2;
        cached_cfg.sensor_flag = SENSOR_FLAG_MOTION_SYNC | SENSOR_FLAG_RIPPLE_CONTROL;
        cached_cfg.light_mode = 0;
        let mut cached_btns = default_buttons();
        cached_btns[3].r#type = 48;
        cached_btns[3].code1 = 233;

        // Mouse reset to factory defaults
        let live_cfg = MouseConfig::default();
        let live_btns = default_buttons();

        let snap = make_snapshot(cached_cfg, cached_btns);
        match evaluate_reconciliation(Some(&snap), &live_cfg, &live_btns) {
            ReconcileDecision::RestoreCacheToMouse { drifted_fields } => {
                assert!(drifted_fields.contains(&"dpi".to_string()));
                assert!(drifted_fields.contains(&"lod".to_string()));
                assert!(drifted_fields.contains(&"sensor".to_string()));
                assert!(drifted_fields.contains(&"rgb".to_string()));
                assert!(drifted_fields.contains(&"buttons".to_string()));
            }
            other => panic!("Expected RestoreCacheToMouse, got {:?}", other),
        }
    }

    #[test]
    fn test_drift_backoff_prevents_infinite_loop_and_recovers_on_change_or_force() {
        let mut tracker = DriftBackoffTracker::default();
        let live_cfg = MouseConfig::default();
        let live_btns = default_buttons();

        // Attempt 1 allowed immediately (no artificial cooldown)
        assert!(tracker.should_allow_resync(&live_cfg, &live_btns, 1_000, false));
        tracker.record_resync(&live_cfg, &live_btns, 1_000);

        // Attempt 2 allowed immediately
        assert!(tracker.should_allow_resync(&live_cfg, &live_btns, 2_000, false));
        tracker.record_resync(&live_cfg, &live_btns, 2_000);

        // 3rd identical stubborn drift stays suppressed until state changes or forced
        assert!(!tracker.should_allow_resync(&live_cfg, &live_btns, 40_000, false));
        assert!(!tracker.should_allow_resync(&live_cfg, &live_btns, 320_000, false));

        // Forced resync (reconnect / manual) still allowed
        assert!(tracker.should_allow_resync(&live_cfg, &live_btns, 40_000, true));

        // Different hardware state allowed immediately (no cooldown blocking a real new reset)
        let mut other_cfg = live_cfg.clone();
        other_cfg.dpi1_value = 400;
        assert!(tracker.should_allow_resync(&other_cfg, &live_btns, 2_100, false));

        tracker.reset();
        assert!(tracker.should_allow_resync(&live_cfg, &live_btns, 2_200, false));
    }
}
