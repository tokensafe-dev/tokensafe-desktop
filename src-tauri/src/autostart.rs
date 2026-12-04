//! "Open at login" without a plugin: a LaunchAgent, a Run key, or an autostart
//! entry. Same mechanism `tokensafe proxy` already uses on macOS.

pub fn is_enabled() -> bool {
    imp::is_enabled()
}

pub fn enable() -> Result<(), String> {
    imp::enable()
}

pub fn disable() -> Result<(), String> {
    imp::disable()
}

#[cfg(target_os = "macos")]
mod imp {
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    use crate::util;

    const LABEL: &str = "dev.tokensafe.desktop";

    fn plist_path() -> PathBuf {
        util::home_dir()
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{LABEL}.plist"))
    }

    fn executable() -> String {
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    }

    pub fn is_enabled() -> bool {
        plist_path().is_file()
    }

    pub fn enable() -> Result<(), String> {
        let path = plist_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let body = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>--hidden</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#,
            executable()
        );
        fs::write(&path, body).map_err(|error| error.to_string())
    }

    pub fn disable() -> Result<(), String> {
        let uid = Command::new("id")
            .arg("-u")
            .output()
            .ok()
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|value| value.trim().to_string())
            .unwrap_or_default();
        if !uid.is_empty() {
            let _ = Command::new("launchctl")
                .args(["bootout", &format!("gui/{uid}/{LABEL}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        match std::fs::remove_file(plist_path()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::process::{Command, Stdio};

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    pub fn is_enabled() -> bool {
        Command::new("reg")
            .args(["query", KEY, "/v", "TokenSafe"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    pub fn enable() -> Result<(), String> {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let value = format!("\"{}\" --hidden", executable.display());
        let status = Command::new("reg")
            .args(["add", KEY, "/v", "TokenSafe", "/t", "REG_SZ", "/d", &value, "/f"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("reg add failed".to_string())
        }
    }

    pub fn disable() -> Result<(), String> {
        let _ = Command::new("reg")
            .args(["delete", KEY, "/v", "TokenSafe", "/f"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use std::fs;
    use std::path::PathBuf;

    use crate::util;

    fn entry_path() -> PathBuf {
        util::home_dir()
            .join(".config")
            .join("autostart")
            .join("tokensafe.desktop")
    }

    pub fn is_enabled() -> bool {
        entry_path().is_file()
    }

    pub fn enable() -> Result<(), String> {
        let path = entry_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let body = format!(
            "[Desktop Entry]\nType=Application\nName=TokenSafe\nComment=TokenSafe control panel\nExec=\"{}\" --hidden\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            executable.display()
        );
        fs::write(&path, body).map_err(|error| error.to_string())
    }

    pub fn disable() -> Result<(), String> {
        match fs::remove_file(entry_path()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}
