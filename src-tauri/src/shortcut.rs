//! Creates the desktop shortcut on request from the tray.
//!
//! Deliberately explicit: an installer that silently drops a file on the
//! Desktop is the behaviour users complain about, and on macOS a Finder alias
//! can only be made with the user's permission anyway.

pub fn create() -> Result<(), String> {
    imp::create()
}

#[cfg(target_os = "macos")]
mod imp {
    use std::path::PathBuf;

    use crate::util;

    /// `.../TokenSafe.app/Contents/MacOS/tokensafe-desktop` -> `.../TokenSafe.app`
    fn bundle() -> Option<PathBuf> {
        let executable = std::env::current_exe().ok()?;
        executable.ancestors().nth(3).map(PathBuf::from)
    }

    /// A symlink, not a Finder alias: an alias needs AppleScript, and macOS
    /// then asks permission to control Finder. A symlink launches the same app
    /// and costs no prompt.
    pub fn create() -> Result<(), String> {
        let bundle = bundle().ok_or_else(|| "could not locate the app bundle".to_string())?;
        let desktop = util::home_dir().join("Desktop");
        std::fs::create_dir_all(&desktop).map_err(|error| error.to_string())?;
        let link = desktop.join("TokenSafe.app");
        match std::fs::symlink_metadata(&link) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let _ = std::fs::remove_file(&link);
            }
            Ok(_) => return Err("a TokenSafe.app already exists on the Desktop".to_string()),
            Err(_) => {}
        }
        std::os::unix::fs::symlink(&bundle, &link).map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::process::{Command, Stdio};

    pub fn create() -> Result<(), String> {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let script = format!(
            "$shell = New-Object -ComObject WScript.Shell; \
             $path = Join-Path ([Environment]::GetFolderPath('Desktop')) 'TokenSafe.lnk'; \
             $link = $shell.CreateShortcut($path); \
             $link.TargetPath = '{}'; \
             $link.Save()",
            executable.display()
        );
        let status = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("could not create the shortcut".to_string())
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    use crate::util;

    fn entry_path() -> PathBuf {
        util::home_dir().join("Desktop").join("tokensafe.desktop")
    }

    pub fn create() -> Result<(), String> {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let path = entry_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let body = format!(
            "[Desktop Entry]\nType=Application\nName=TokenSafe\nComment=TokenSafe control panel\nExec=\"{}\"\nTerminal=false\n",
            executable.display()
        );
        fs::write(&path, body).map_err(|error| error.to_string())?;
        let mut permissions = fs::metadata(&path).map_err(|error| error.to_string())?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).map_err(|error| error.to_string())?;
        // GNOME asks for an explicit trust flag before it runs a desktop file.
        let _ = Command::new("gio")
            .args([
                "set",
                &path.display().to_string(),
                "metadata::trusted",
                "true",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(())
    }
}
