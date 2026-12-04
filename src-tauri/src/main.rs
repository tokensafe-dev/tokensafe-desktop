#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! TokenSafe desktop shell: a tray icon plus one window over the local panel.
//!
//! The UI is not reimplemented here. The window first shows a bundled splash,
//! then navigates to `http://127.0.0.1:<port>/` served by the same Python
//! engine `tokensafe panel` uses, so the browser path and the app never drift.

mod autostart;
mod engine;
mod shortcut;
mod single;
mod util;

use std::sync::Mutex;
use std::thread;

use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry,
};

const MAIN: &str = "main";

struct Shell {
    engine: Mutex<engine::Engine>,
    login_item: Mutex<Option<CheckMenuItem<Wry>>>,
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![install_cli])
        .setup(|app| {
            let handle = app.handle().clone();
            let Some(listener) = single::acquire() else {
                // Another instance owns the tray: bring it forward and leave.
                single::ask_existing_to_show();
                std::process::exit(0);
            };

            app.manage(Shell {
                engine: Mutex::new(engine::Engine::idle()),
                login_item: Mutex::new(None),
            });

            let window = create_window(&handle)?;
            if std::env::args().any(|argument| argument == "--hidden") {
                let _ = window.hide();
            }

            build_tray(&handle)?;
            single::serve(listener, {
                let handle = handle.clone();
                move || show_window(&handle)
            });
            boot(handle);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("TokenSafe desktop failed to start")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                shutdown_engine(app);
            }
        });
}

fn create_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("TokenSafe")
        .inner_size(1280.0, 820.0)
        .min_inner_size(920.0, 620.0)
        .center()
        .build()?;
    let handle = window.clone();
    window.on_window_event(move |event| {
        // Closing the window keeps the engine (and the tray) alive.
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = handle.hide();
        }
    });
    Ok(window)
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Panel", true, None::<&str>)?;
    let restart = MenuItem::with_id(app, "restart", "Restart Engine", true, None::<&str>)?;
    let copy = MenuItem::with_id(app, "copy", "Copy Panel URL", true, None::<&str>)?;
    let browser = MenuItem::with_id(app, "browser", "Open in Browser", true, None::<&str>)?;
    let add_shortcut =
        MenuItem::with_id(app, "shortcut", "Add Desktop Shortcut", true, None::<&str>)?;
    let login = CheckMenuItem::with_id(
        app,
        "login",
        "Open at Login",
        true,
        autostart::is_enabled(),
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit TokenSafe", true, None::<&str>)?;
    let first_separator = PredefinedMenuItem::separator(app)?;
    let second_separator = PredefinedMenuItem::separator(app)?;

    if let Some(state) = app.try_state::<Shell>() {
        if let Ok(mut slot) = state.login_item.lock() {
            *slot = Some(login.clone());
        }
    }

    let items: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = vec![
        &open,
        &restart,
        &copy,
        &browser,
        &first_separator,
        &add_shortcut,
        &login,
        &second_separator,
        &quit,
    ];
    let menu = Menu::with_items(app, &items)?;

    let mut builder = TrayIconBuilder::with_id("tokensafe")
        .tooltip("TokenSafe")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        "open" => show_window(app),
        "restart" => restart_engine(app),
        "copy" => {
            if let Some(url) = current_url(app) {
                let _ = util::copy(&url);
            }
        }
        "browser" => {
            if let Some(url) = current_url(app) {
                util::open_url(&url);
            }
        }
        "shortcut" => match shortcut::create() {
            Ok(()) => {}
            Err(error) => {
                util::notify("TokenSafe", &format!("Shortcut failed: {error}"));
                alert(app, &format!("Could not create the desktop shortcut: {error}"));
            }
        },
        "login" => toggle_login(app),
        "quit" => {
            shutdown_engine(app);
            app.exit(0);
        }
        _ => {}
    }
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn current_url(app: &AppHandle) -> Option<String> {
    if let Some(state) = app.try_state::<Shell>() {
        if let Ok(slot) = state.engine.lock() {
            if !slot.url.is_empty() {
                return Some(slot.url.clone());
            }
        }
    }
    engine::live_url()
}

fn toggle_login(app: &AppHandle) {
    let result = if autostart::is_enabled() {
        autostart::disable()
    } else {
        autostart::enable()
    };
    let enabled = autostart::is_enabled();
    if let Some(state) = app.try_state::<Shell>() {
        if let Ok(slot) = state.login_item.lock() {
            if let Some(item) = slot.as_ref() {
                let _ = item.set_checked(enabled);
            }
        }
    }
    if let Err(error) = result {
        util::notify("TokenSafe", &format!("Login start failed: {error}"));
        alert(app, &format!("Could not change login start: {error}"));
    }
}

/// In-window message. A native dialog or notification would need an OS
/// permission; an alert rendered by the app's own webview needs none.
fn alert(app: &AppHandle, message: &str) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let literal = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".to_string());
        let _ = window.eval(&format!("window.alert({literal});"));
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn boot(app: AppHandle) {
    thread::spawn(move || match engine::ensure() {
        Ok(engine) => install_engine(&app, engine),
        Err(message) => show_boot_error(&app, &message),
    });
}

fn restart_engine(app: &AppHandle) {
    let handle = app.clone();
    thread::spawn(move || {
        shutdown_engine(&handle);
        match engine::ensure() {
            Ok(engine) => install_engine(&handle, engine),
            Err(message) => {
                util::notify("TokenSafe", &format!("Engine restart failed: {message}"));
                show_boot_error(&handle, &message);
            }
        }
    });
}

fn install_engine(app: &AppHandle, engine: engine::Engine) {
    let url = engine.url.clone();
    if let Some(state) = app.try_state::<Shell>() {
        if let Ok(mut slot) = state.engine.lock() {
            *slot = engine;
        }
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window(MAIN) {
            if let Ok(parsed) = tauri::Url::parse(&url) {
                let _ = window.navigate(parsed);
            }
            let _ = window.show();
            let _ = window.set_focus();
        }
    });
}

fn show_boot_error(app: &AppHandle, message: &str) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let literal = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".to_string());
        // The splash can offer to install the CLI, but only for that one reason.
        let hook = if message.contains("CLI was not found") {
            "__tsMissingCli"
        } else {
            "__tsError"
        };
        let _ = window.eval(&format!("window.{hook} && window.{hook}({literal});"));
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The splash's install button. Only the bundled page can reach this: the
/// capability is scoped to the local origin, and the panel is a remote URL.
#[tauri::command]
async fn install_cli(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(engine::install_cli)
        .await
        .map_err(|error| error.to_string())??;
    let handle = app.clone();
    thread::spawn(move || match engine::ensure() {
        Ok(engine) => install_engine(&handle, engine),
        Err(message) => show_boot_error(&handle, &message),
    });
    Ok("installed".to_string())
}

fn shutdown_engine(app: &AppHandle) {
    if let Some(state) = app.try_state::<Shell>() {
        if let Ok(mut slot) = state.engine.lock() {
            slot.shutdown();
        }
    }
}
