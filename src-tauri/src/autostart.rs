use std::path::Path;

pub const AUTOSTART_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
pub const AUTOSTART_VALUE_NAME: &str = "KSnakeX11ControlCenter";

pub fn format_autostart_command(exe_path: &Path) -> String {
    format!("\"{}\" --minimized", exe_path.to_string_lossy())
}

#[cfg(all(target_os = "windows", not(test)))]
pub fn is_autostart_enabled() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let output = std::process::Command::new("reg")
        .args(["query", AUTOSTART_REG_KEY, "/v", AUTOSTART_VALUE_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    match output {
        Ok(out) => out.status.success(),
        Err(_) => false,
    }
}

#[cfg(any(not(target_os = "windows"), test))]
pub fn is_autostart_enabled() -> bool {
    false
}

#[cfg(all(target_os = "windows", not(test)))]
pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Falha ao localizar executavel atual: {}", e))?;
        let command = format_autostart_command(&exe_path);
        let output = std::process::Command::new("reg")
            .args([
                "add",
                AUTOSTART_REG_KEY,
                "/v",
                AUTOSTART_VALUE_NAME,
                "/t",
                "REG_SZ",
                "/d",
                &command,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Falha ao registrar inicializacao com Windows: {}", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "Nao foi possivel ativar inicializacao com Windows: {}",
                stderr.trim()
            ));
        }
        Ok(())
    } else {
        if !is_autostart_enabled() {
            return Ok(());
        }
        let output = std::process::Command::new("reg")
            .args(["delete", AUTOSTART_REG_KEY, "/v", AUTOSTART_VALUE_NAME, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Falha ao remover inicializacao com Windows: {}", e))?;

        if !output.status.success() && is_autostart_enabled() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "Nao foi possivel desativar inicializacao com Windows: {}",
                stderr.trim()
            ));
        }
        Ok(())
    }
}

#[cfg(any(not(target_os = "windows"), test))]
pub fn set_autostart_enabled(_enabled: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_format_autostart_command_quotes_spaces() {
        let path = PathBuf::from(r"C:\Program Files\K-Snake X11\K-Snake-X11-Control-Center.exe");
        let cmd = format_autostart_command(&path);
        assert_eq!(
            cmd,
            r#""C:\Program Files\K-Snake X11\K-Snake-X11-Control-Center.exe" --minimized"#
        );
    }
}
