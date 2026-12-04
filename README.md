# TokenSafe Desktop

A thin desktop shell around the TokenSafe control panel: a menu-bar/tray icon,
one native window, login start, and a desktop shortcut on request.

It is **not** a second implementation of the panel. The window loads
`http://127.0.0.1:<port>/` served by the same Python engine `tokensafe panel`
uses, so the app and the browser can never drift, and the app adds no new
runtime to the CLI package (`npm i -g tokensafe` stays lean).

```
┌──────────────┐   spawn / reuse    ┌────────────────────────────┐
│ Tauri shell  │ ─────────────────▶ │ tokensafe panel (Python)   │
│ tray + window│ ◀──── /healthz ─── │ 127.0.0.1:<port>           │
└──────────────┘                    └────────────────────────────┘
        │                                       │
        └──────── ~/.tokensafe/data/panel.json ─┘
```

## How it finds the engine

The engine contract is two facts on disk:

- `~/.tokensafe/data/panel.json` (`TOKENSAFE_HOME` respected) is written by
  `tokensafe panel` after it binds, and removed when it exits cleanly:

  ```json
  {"schema": 1, "kind": "tokensafe-panel", "pid": 8460,
   "host": "127.0.0.1", "port": 7788, "url": "http://127.0.0.1:7788/",
   "project": "/path/to/repo", "started_at": 1796383693.7, "version": "5.6.0"}
  ```

- `GET /healthz` answers `{"ok": true, "kind": "tokensafe-panel", "pid": 8460}`
  without a token. The shell trusts the URL only when the pid in the health
  answer matches the pid in the file — a stale record and a reused pid both
  look alive on disk.

That gives the shell three behaviours for free:

| Situation | What the shell does |
| --- | --- |
| A panel already runs (started in a terminal) | Reuses it, never starts a second one |
| Nothing runs | Spawns `tokensafe panel --no-open --port 0 --print-port` |
| The shell started the engine and the user quits | Stops it (SIGTERM); a panel the user started is left alone |

Engine stdout/stderr go to `~/.tokensafe/data/desktop-engine.log`.

The shell refuses an engine older than **5.7.0**: the state file and
`--print-port` are what make reuse possible, and an older CLI would bind a
panel the app could never address. Set `TOKENSAFE_DESKTOP_DEV=1` to skip the
gate for a checkout whose version file is not bumped yet.

## Permissions

The shell asks for none at startup, and it avoids the OS features that would
force a prompt:

| Temptation | What the app does instead |
| --- | --- |
| Treat the launch directory as a project and scan it | Runs the engine in `~/.tokensafe/data/desktop-cwd`; the panel itself also refuses `$HOME` and TokenSafe's own state dir as session roots. Walking `$HOME` is what made macOS ask for **Photos, Music and Applications** in one go |
| Finder alias for the Desktop shortcut | A symlink, created only when the menu item is pressed — an alias needs AppleScript, which asks to control Finder |
| Toast notifications | A line in `~/.tokensafe/data/desktop.log`; `osascript display notification` asks for Automation |
| The user's login shell to locate `tokensafe` | Fixed install dirs plus nvm / volta / asdf bins — `zsh -lic` sources rc files, which can touch protected folders |

The only prompt left is macOS asking for the Desktop folder the first time
**Add Desktop Shortcut** is pressed, which is what that button is for.

## What the tray offers

- **Open Panel** — show the window (closing the window only hides it)
- **Restart Engine** — stop and respawn; the window follows the new port
- **Copy Panel URL** / **Open in Browser** — handoff to the browser
- **Add Desktop Shortcut** — Finder alias on macOS, `.lnk` on Windows,
  `~/Desktop/tokensafe.desktop` on Linux (explicit, never silent)
- **Open at Login** — LaunchAgent / `HKCU\...\Run` / `~/.config/autostart`
- **Quit TokenSafe**

Login start passes `--hidden`, so the app comes up in the tray without
stealing focus.

## Where the engine binary comes from

The shell looks for `tokensafe` in, in order:

1. `$TOKENSAFE_CLI`
2. `~/.tokensafe/bin`, `~/.local/bin`, `~/.npm-global/bin`, `~/.bun/bin`,
   `/usr/local/bin`, `/opt/homebrew/bin`, `%APPDATA%\npm`
3. the user's login shell (`$SHELL -lic 'command -v tokensafe'`) — a GUI app on
   macOS inherits almost no `PATH`

Without the CLI the window says so and offers **Install TokenSafe CLI**, which
runs `npm i -g tokensafe` and then reuses the normal boot path. Nothing is
installed on its own: the first launch of a GUI app is the wrong place for a
silent package install, and a failed install shows npm's own last lines.
The IPC capability behind that button is scoped to the bundled splash — the
panel is loaded from `http://127.0.0.1:<port>` and gets no IPC at all.

## Build

```bash
cargo tauri build            # .app + .dmg (macOS), .exe/.msi, .deb/.AppImage
cargo tauri build --debug    # fast loop, unsigned
cargo tauri dev              # run against the bundled splash + live engine
```

Icons come from the brand SVG: `cargo tauri icon ../tokensafe/assets/logo.svg`.

Release builds are unsigned locally; CI signs and notarizes with
`APPLE_CERTIFICATE`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`,
`APPLE_TEAM_ID`.

## Roadmap

- Sparkle-style auto-update (`tauri-plugin-updater` + a signing key)
- `tokensafe desktop --install` that fetches the matching release asset and
  verifies its checksum, mirroring `bin/python-runtime.json`
