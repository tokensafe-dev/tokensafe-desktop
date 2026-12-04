//! Starts or reuses `tokensafe panel` and reports the URL it answers on.
//!
//! The contract is deliberately tiny: the engine advertises `{pid, url}` in
//! `<TOKENSAFE_HOME>/data/panel.json` and answers `GET /healthz` without a
//! token. That is enough for the shell to reuse a panel the user started in a
//! terminal, to restart a wedged one, and to stop only what it started.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::util;

const START_TIMEOUT: Duration = Duration::from_secs(25);

pub struct Engine {
    pub url: String,
    child: Option<Child>,
    owned: bool,
}

impl Engine {
    pub fn idle() -> Engine {
        Engine { url: String::new(), child: None, owned: false }
    }

    /// Stop the engine, but only if this app started it. A panel the user ran
    /// in a terminal keeps running — they own that process, not the tray.
    pub fn shutdown(&mut self) {
        if !self.owned {
            return;
        }
        if let Some(mut child) = self.child.take() {
            terminate(&mut child);
        }
        self.owned = false;
        self.url.clear();
    }
}

pub fn state_path() -> PathBuf {
    util::tokensafe_home().join("data").join("panel.json")
}

pub fn log_path() -> PathBuf {
    util::tokensafe_home().join("data").join("desktop-engine.log")
}

fn read_state() -> Option<Value> {
    let raw = fs::read_to_string(state_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

fn probe(url: &str) -> Option<Value> {
    let rest = url.strip_prefix("http://")?;
    let hostport = rest.split('/').next()?;
    let mut stream = TcpStream::connect(hostport).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(800))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(800))).ok()?;
    write!(
        stream,
        "GET /healthz HTTP/1.1\r\nHost: {hostport}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).ok()?;
    let body = raw.split("\r\n\r\n").nth(1)?;
    serde_json::from_str(body.trim()).ok()
}

/// The URL of a panel that still answers, or None. A pid alone proves nothing:
/// a stale record and a reused pid both look alive on disk.
pub fn live_url() -> Option<String> {
    let state = read_state()?;
    let url = state.get("url")?.as_str()?.to_string();
    let health = probe(&url)?;
    if health.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let recorded = state.get("pid").and_then(Value::as_u64);
    let answering = health.get("pid").and_then(Value::as_u64);
    if let (Some(recorded), Some(answering)) = (recorded, answering) {
        if recorded != answering {
            return None;
        }
    }
    Some(url)
}

pub fn ensure() -> Result<Engine, String> {
    if let Some(url) = live_url() {
        return Ok(Engine { url, child: None, owned: false });
    }
    let cli = find_cli().ok_or_else(|| {
        "The TokenSafe CLI was not found. Install it with `npm i -g tokensafe`, then reopen this app."
            .to_string()
    })?;
    check_engine_capabilities(&cli)?;
    let mut child = spawn(&cli)?;
    match wait_for_panel(&mut child) {
        Ok(url) => Ok(Engine { url, child: Some(child), owned: true }),
        Err(message) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(message)
        }
    }
}

fn spawn(cli: &Path) -> Result<Child, String> {
    if let Some(parent) = log_path().parent() {
        let _ = fs::create_dir_all(parent);
    }
    let log = OpenOptions::new().create(true).append(true).open(log_path()).ok();
    let mut command = spawnable(cli);
    command
        .args(["panel", "--no-open", "--port", "0", "--print-port"])
        // A bundle launched from Finder starts in `/`, and the panel treats its
        // cwd as the current project and scans it — `$HOME` made macOS ask for
        // Photos, Music, Applications and every other protected folder at once.
        .current_dir(engine_cwd())
        .stdin(Stdio::null());
    match log {
        Some(file) => {
            let errors = file.try_clone().map_err(|error| error.to_string())?;
            command.stdout(Stdio::from(file)).stderr(Stdio::from(errors));
        }
        None => {
            command.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    command
        .spawn()
        .map_err(|error| format!("could not start `{}`: {error}", cli.display()))
}

/// Windows ships the CLI as `tokensafe.cmd`, which CreateProcess cannot run directly.
#[cfg(target_os = "windows")]
fn spawnable(cli: &Path) -> Command {
    let extension = cli
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension == "cmd" || extension == "bat" {
        let mut command = Command::new("cmd");
        command.arg("/C").arg(cli);
        return command;
    }
    Command::new(cli)
}

#[cfg(not(target_os = "windows"))]
fn spawnable(cli: &Path) -> Command {
    Command::new(cli)
}

/// A neutral working directory for the engine: empty, inside TokenSafe's own
/// state, so no user folder is scanned and no permission dialog is raised.
fn engine_cwd() -> PathBuf {
    let path = util::tokensafe_home().join("data").join("desktop-cwd");
    let _ = fs::create_dir_all(&path);
    path
}

/// The state file and `--print-port` are features, not a version number: 5.7.0
/// shipped without them, and comparing versions would let that CLI through to a
/// 25-second timeout. Ask the CLI what its `panel` command supports instead.
fn check_engine_capabilities(cli: &Path) -> Result<(), String> {
    if std::env::var_os("TOKENSAFE_DESKTOP_DEV").is_some() {
        return Ok(());
    }
    let mut command = spawnable(cli);
    let output = command
        .args(["panel", "--help"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("could not ask `{}` what it supports: {error}", cli.display()))?;
    let help = String::from_utf8_lossy(&output.stdout);
    if help.contains("--state-file") && help.contains("--print-port") {
        return Ok(());
    }
    Err(format!(
        "The TokenSafe CLI at `{}` is too old for the desktop app. Update it with `npm i -g tokensafe@latest`, then reopen this window.",
        cli.display()
    ))
}

fn wait_for_panel(child: &mut Child) -> Result<String, String> {
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        if let Some(url) = live_url() {
            return Ok(url);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                return Err(format!(
                    "`tokensafe panel` exited with {status} before answering. Details: {}",
                    log_path().display()
                ))
            }
            Ok(None) => {}
            Err(error) => return Err(format!("lost track of `tokensafe panel`: {error}")),
        }
        thread::sleep(Duration::from_millis(150));
    }
    Err(format!(
        "`tokensafe panel` did not answer within {}s. Details: {}",
        START_TIMEOUT.as_secs(),
        log_path().display()
    ))
}

/// Directories a node-managed CLI can live in. No login shell: sourcing the
/// user's rc files is slower and can touch protected folders.
fn bin_dirs() -> Vec<PathBuf> {
    let home = util::home_dir();
    let mut dirs = vec![
        // `~/.tokensafe/current` is the engine's own record of the installed
        // package (npm and install.sh both point it at the checkout).
        util::tokensafe_home().join("current").join("bin"),
        util::tokensafe_home().join("bin"),
        home.join(".local").join("bin"),
        home.join(".npm-global").join("bin"),
        home.join(".bun").join("bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
    ];
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    // nvm/volta/asdf keep node CLIs in versioned or shim directories that no
    // fixed PATH covers.
    if let Ok(entries) = fs::read_dir(home.join(".nvm").join("versions").join("node")) {
        for entry in entries.flatten() {
            dirs.push(entry.path().join("bin"));
        }
    }
    dirs.push(home.join(".volta").join("bin"));
    dirs.push(home.join(".asdf").join("shims"));
    dirs
}

pub fn find_cli() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("TOKENSAFE_CLI") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    let names: &[&str] = if cfg!(windows) {
        &["tokensafe.cmd", "tokensafe.exe", "tokensafe"]
    } else {
        &["tokensafe"]
    };
    for dir in bin_dirs() {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn find_npm() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["npm.cmd", "npm.exe", "npm"]
    } else {
        &["npm"]
    };
    for dir in bin_dirs() {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Install the engine the way the user would: `npm i -g tokensafe`.
/// Runs only from the splash button, never on its own.
pub fn install_cli() -> Result<(), String> {
    let npm = find_npm().ok_or_else(|| {
        "npm was not found on this machine. Install Node.js, or run `npm i -g tokensafe` yourself."
            .to_string()
    })?;
    let mut command = spawnable(&npm);
    let output = command
        .args(["install", "-g", "tokensafe"])
        .current_dir(util::home_dir())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("could not run `{}`: {error}", npm.display()))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    util::notify("install", &text);
    if output.status.success() {
        return Ok(());
    }
    Err(last_lines(&text, 4))
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(count);
    lines[start..].join("\n")
}

fn terminate(child: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(80));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
