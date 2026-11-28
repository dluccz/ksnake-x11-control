#[cfg(all(target_os = "windows", not(test)))]
pub fn system_idle_ms() -> u64 {
    #[repr(C)]
    struct LastInputInfo {
        cb_size: u32,
        dw_time: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }

    let mut info = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        dw_time: 0,
    };

    // SAFETY: LastInputInfo is repr(C) with cb_size initialized as required by Win32 GetLastInputInfo.
    unsafe {
        if GetLastInputInfo(&mut info) == 0 {
            return 0;
        }
        let now = GetTickCount();
        now.wrapping_sub(info.dw_time) as u64
    }
}

#[cfg(any(not(target_os = "windows"), test))]
pub fn system_idle_ms() -> u64 {
    0
}

pub fn should_run_idle_drift_check(
    idle_ms: u64,
    last_check_ms: Option<u64>,
    now_ms: u64,
    min_idle_ms: u64,
    min_interval_ms: u64,
) -> bool {
    if idle_ms < min_idle_ms {
        return false;
    }
    match last_check_ms {
        Some(prev) => now_ms.saturating_sub(prev) >= min_interval_ms,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_idle_drift_check_blocks_during_active_use_and_respects_interval() {
        // Active gameplay (idle = 50ms) -> strictly blocked
        assert!(!should_run_idle_drift_check(50, None, 100_000, 20_000, 180_000));
        // Idle 19.9s -> still blocked
        assert!(!should_run_idle_drift_check(19_900, None, 100_000, 20_000, 180_000));
        // Idle 20s and never checked -> allowed
        assert!(should_run_idle_drift_check(20_000, None, 100_000, 20_000, 180_000));
        // Checked 60s ago -> blocked until 180s elapsed
        assert!(!should_run_idle_drift_check(
            25_000,
            Some(100_000),
            160_000,
            20_000,
            180_000
        ));
        // Checked 180s ago and idle >= 20s -> allowed
        assert!(should_run_idle_drift_check(
            25_000,
            Some(100_000),
            280_000,
            20_000,
            180_000
        ));
    }
}
