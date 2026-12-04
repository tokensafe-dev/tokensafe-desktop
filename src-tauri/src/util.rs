//! Small OS bridges: paths, the browser, the clipboard, notifications.
//!
//! Tauri plugins exist for all of these; they would add a permission surface to
//! a window that loads a remote (loopback) page, so the shell shells out instead.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub fn home_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home);
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(profile);
    }
    PathBuf::from(".")
}

pub fn tokensafe_home() -> PathBuf {
    std::env::var_os("TOKENSAFE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".tokensafe"))
}

pub fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]).arg(url);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn copy(text: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut child = Command::new("pbcopy").stdin(Stdio::piped()).spawn()?;
    #[cfg(target_os = "windows")]
    let mut child = Command::new("clip").stdin(Stdio::piped()).spawn()?;
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut child = Command::new("xclip")
        .args(["-selection", "clipboard"])
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    let _ = child.wait();
    Ok(())
}

/// Feedback without an OS permission. A toast on macOS means `osascript`
/// (Automation) or the notification centre — neither is worth a prompt for a
/// one-line confirmation, so messages go to TokenSafe's own log instead.
pub fn notify(title: &str, body: &str) {
    let path = tokensafe_home().join("data").join("desktop.log");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{stamp} {title}: {body}");
    }
}
