//! YTAmp: a Winamp 2 shell (rendered by Webamp) driving YouTube Music.
//!
//! Two webviews:
//! * `main`    – a transparent, borderless overlay the size of the screen's work
//!               area. Webamp draws the classic windows inside it, so they can be
//!               dragged, docked and snapped exactly like the original. Areas with
//!               no Winamp window are click-through (see `hit_test_loop`).
//! * `library` – music.youtube.com in a normal window (the "Media Library").
//!               An injected adapter (`ytm-bridge.js`) reports playback state and
//!               runs the transport / EQ commands the Winamp UI sends.

use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

const YTM_URL: &str = "https://music.youtube.com/";
const BRIDGE_JS: &str = include_str!("ytm-bridge.js");

#[derive(Default)]
struct Shared {
    /// Rectangles (CSS px, relative to the overlay) that should receive the mouse.
    regions: Mutex<Vec<[f64; 4]>>,
    /// True while a mouse button is held inside a Winamp window (dragging).
    captured: AtomicBool,
    on_top: AtomicBool,
}

// ---------------------------------------------------------------------------
// Commands called by the YouTube Music adapter (remote origin, see capabilities)
// ---------------------------------------------------------------------------

#[tauri::command]
fn ytm_state(app: AppHandle, state: Value) {
    let _ = app.emit_to("main", "ytm-state", state);
}

#[tauri::command]
fn ytm_vis(app: AppHandle, data: String) {
    let _ = app.emit_to("main", "ytm-vis", data);
}

// ---------------------------------------------------------------------------
// Commands called by the Winamp overlay
// ---------------------------------------------------------------------------

#[tauri::command]
fn ytm_command(app: AppHandle, command: String, value: Option<Value>) -> Result<(), String> {
    let library = app.get_webview_window("library").ok_or("library window missing")?;
    let payload = serde_json::json!({ "cmd": command, "value": value });
    // The payload is serialized JSON, so it is a safe JS literal.
    let js = format!("window.__ytampBridge && window.__ytampBridge.command({payload});");
    library.eval(&js).map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_library(app: AppHandle, show: Option<bool>) {
    toggle_library_window(&app, show);
}

#[tauri::command]
fn set_hit_regions(state: tauri::State<'_, Shared>, rects: Vec<[f64; 4]>) {
    *state.regions.lock().unwrap() = rects;
}

#[tauri::command]
fn set_pointer_captured(state: tauri::State<'_, Shared>, captured: bool) {
    state.captured.store(captured, Ordering::Relaxed);
}

#[tauri::command]
fn minimize_player(app: AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.minimize();
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn set_always_on_top(app: AppHandle, on: bool) {
    app.state::<Shared>().on_top.store(on, Ordering::Relaxed);
    if let Ok(menu) = build_menu(&app) {
        let _ = app.set_menu(menu);
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.set_always_on_top(on);
    }
}

/// Development aid: lets the overlay print to the terminal running `tauri dev`.
#[tauri::command]
fn debug_log(message: String) {
    if cfg!(debug_assertions) {
        eprintln!("[overlay] {message}");
    }
}

#[derive(Serialize)]
struct UserSkin {
    name: String,
    file: String,
}

fn skins_dir(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("Skins");
    let _ = fs::create_dir_all(&dir);
    dir
}

#[tauri::command]
fn user_skins(app: AppHandle) -> Vec<UserSkin> {
    let mut skins: Vec<UserSkin> = fs::read_dir(skins_dir(&app))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            if ext != "wsz" && ext != "zip" {
                return None;
            }
            Some(UserSkin {
                name: path.file_stem()?.to_string_lossy().replace('_', " "),
                file: path.file_name()?.to_string_lossy().into_owned(),
            })
        })
        .collect();
    skins.sort_by_key(|s| s.name.to_lowercase());
    skins
}

#[tauri::command]
fn read_user_skin(app: AppHandle, file: String) -> Result<tauri::ipc::Response, String> {
    // Only plain file names inside the skins folder.
    if file.contains('/') || file.contains('\\') || file.starts_with('.') {
        return Err("invalid skin name".into());
    }
    let bytes = fs::read(skins_dir(&app).join(file)).map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn open_skins_folder(app: AppHandle) {
    reveal(&skins_dir(&app));
}

fn reveal(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(path).spawn();
}

// ---------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------

fn toggle_library_window(app: &AppHandle, show: Option<bool>) {
    let Some(library) = app.get_webview_window("library") else {
        return;
    };
    let visible = library.is_visible().unwrap_or(false);
    let minimized = library.is_minimized().unwrap_or(false);
    let want = show.unwrap_or(!visible || minimized);
    if want {
        let _ = library.unminimize();
        let _ = library.show();
        let _ = library.set_focus();
    } else {
        let _ = library.hide();
    }
}

fn build_overlay(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("YTAmp")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .accept_first_mouse(true)
        .disable_drag_drop_handler()
        .visible(false);

    // Cover the primary monitor's work area (excludes the menu bar and dock).
    if let Some(monitor) = app.primary_monitor()? {
        let scale = monitor.scale_factor();
        let area = monitor.work_area();
        let pos = area.position.to_logical::<f64>(scale);
        let size = area.size.to_logical::<f64>(scale);
        builder = builder.position(pos.x, pos.y).inner_size(size.width, size.height);
    } else {
        builder = builder.inner_size(1280.0, 800.0).center();
    }

    let window = builder.build()?;
    window.on_window_event({
        let app = app.clone();
        move |event| {
            if let WindowEvent::CloseRequested { .. } = event {
                app.exit(0);
            }
        }
    });
    Ok(window)
}

fn build_library(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    // `YTAMP_START_URL` (debug builds only) opens a specific YouTube Music page.
    let start = std::env::var("YTAMP_START_URL")
        .ok()
        .filter(|u| cfg!(debug_assertions) && u.starts_with("https://music.youtube.com/"))
        .unwrap_or_else(|| YTM_URL.to_string());
    let mut builder = WebviewWindowBuilder::new(
        app,
        "library",
        WebviewUrl::External(start.parse().expect("valid url")),
    )
    .title("Winamp Library — YouTube Music")
    .min_inner_size(640.0, 420.0)
    .visible(false)
    .initialization_script(BRIDGE_JS)
    .on_navigation(|url| {
        // Keep the library on Google/YouTube; everything else opens in the browser.
        let host = url.host_str().unwrap_or("");
        let allowed = ["youtube.com", "google.com", "gstatic.com", "googleusercontent.com", "youtube-nocookie.com"]
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")));
        if !allowed && (url.scheme() == "https" || url.scheme() == "http") {
            reveal_url(url.as_str());
            return false;
        }
        true
    });

    // First launch puts Winamp at the top left (see main.ts); the library sits
    // to its right.
    builder = match app.primary_monitor()? {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            let pos = area.position.to_logical::<f64>(scale);
            let size = area.size.to_logical::<f64>(scale);
            // main.ts starts in double size on screens at least 1800pt wide.
            let winamp_width = if size.width >= 1800.0 { 550.0 } else { 275.0 };
            let left = (40.0 + winamp_width + 30.0_f64).min((size.width - 640.0).max(0.0));
            let width = (size.width - left - 30.0).clamp(640.0, 1180.0);
            let height = (size.height - 80.0).clamp(420.0, 800.0);
            builder.position(pos.x + left, pos.y + 40.0).inner_size(width, height)
        }
        None => builder.inner_size(1180.0, 780.0).center(),
    };

    // YouTube Music refuses unknown WebKit user agents, so present as Safari.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        builder = builder.user_agent(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15",
        );
    }

    let window = builder.build()?;
    window.on_window_event({
        let window = window.clone();
        move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Closing the library only hides it; playback continues.
                api.prevent_close();
                let _ = window.hide();
            }
        }
    });
    Ok(window)
}

fn reveal_url(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// The overlay is as big as the screen, but only the Winamp windows should be
/// clickable. Poll the cursor and toggle "ignore cursor events" so clicks on
/// empty areas fall through to whatever is underneath.
fn hit_test_loop(app: AppHandle) {
    thread::spawn(move || {
        let mut ignoring: Option<bool> = None;
        loop {
            thread::sleep(Duration::from_millis(16));
            let Some(main) = app.get_webview_window("main") else {
                continue;
            };
            let state = app.state::<Shared>();
            let inside = if state.captured.load(Ordering::Relaxed) {
                true
            } else {
                let (Ok(cursor), Ok(origin), Ok(scale)) =
                    (app.cursor_position(), main.inner_position(), main.scale_factor())
                else {
                    continue;
                };
                let x = (cursor.x - origin.x as f64) / scale;
                let y = (cursor.y - origin.y as f64) / scale;
                state
                    .regions
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|[l, t, w, h]| x >= *l && x < l + w && y >= *t && y < t + h)
            };
            let ignore = !inside;
            if ignoring != Some(ignore) {
                if main.set_ignore_cursor_events(ignore).is_ok() {
                    ignoring = Some(ignore);
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Native menu
// ---------------------------------------------------------------------------

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let app_menu = Submenu::with_items(
        app,
        "YTAmp",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About YTAmp"), None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    // Needed so copy/paste work in the YouTube Music search box on macOS.
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let playback = Submenu::with_items(
        app,
        "Playback",
        true,
        &[
            &MenuItem::with_id(app, "pb:previous", "Previous", true, None::<&str>)?,
            &MenuItem::with_id(app, "pb:play", "Play", true, None::<&str>)?,
            &MenuItem::with_id(app, "pb:pause", "Pause", true, None::<&str>)?,
            &MenuItem::with_id(app, "pb:stop", "Stop", true, None::<&str>)?,
            &MenuItem::with_id(app, "pb:next", "Next", true, None::<&str>)?,
        ],
    )?;
    let skins = build_skins_menu(app)?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &MenuItem::with_id(app, "win:library", "Media Library (YouTube Music)", true, Some("CmdOrCtrl+L"))?,
            &CheckMenuItem::with_id(
                app,
                "win:ontop",
                "Always on Top",
                true,
                app.state::<Shared>().on_top.load(Ordering::Relaxed),
                Some("CmdOrCtrl+Alt+A"),
            )?,
            &MenuItem::with_id(app, "win:double", "Double Size", true, Some("CmdOrCtrl+D"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::minimize(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &edit, &playback, &skins, &window])
}

#[derive(serde::Deserialize)]
struct BundledSkin {
    file: String,
    name: String,
    group: String,
}

const BUNDLED_SKINS: &str = include_str!("../../public/skins/skins.json");

fn build_skins_menu(app: &AppHandle) -> tauri::Result<Submenu<tauri::Wry>> {
    let menu = Submenu::new(app, "Skins", true)?;
    menu.append(&MenuItem::with_id(app, "skin:base", "<Base Skin> Winamp 2.91", true, None::<&str>)?)?;
    let bundled: Vec<BundledSkin> = serde_json::from_str(BUNDLED_SKINS).unwrap_or_default();
    let mut group = String::new();
    for skin in &bundled {
        if skin.group != group {
            group = skin.group.clone();
            menu.append(&PredefinedMenuItem::separator(app)?)?;
            menu.append(&MenuItem::new(app, &group, false, None::<&str>)?)?;
        }
        let id = format!("skin:bundled:{}", skin.file);
        menu.append(&MenuItem::with_id(app, id, &skin.name, true, None::<&str>)?)?;
    }
    let user = user_skins(app.clone());
    if !user.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        menu.append(&MenuItem::new(app, "Skins Folder", false, None::<&str>)?)?;
        for skin in user {
            let id = format!("skin:user:{}", skin.file);
            menu.append(&MenuItem::with_id(app, id, &skin.name, true, None::<&str>)?)?;
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "skin:next", "Next Skin", true, Some("CmdOrCtrl+]"))?)?;
    menu.append(&MenuItem::with_id(app, "skin:previous", "Previous Skin", true, Some("CmdOrCtrl+["))?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "skin:folder", "Open Skins Folder", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "skin:reload", "Rescan Skins Folder", true, None::<&str>)?)?;
    Ok(menu)
}

fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        "win:library" => toggle_library_window(app, None),
        "win:ontop" => {
            let state = app.state::<Shared>();
            let on = !state.on_top.load(Ordering::Relaxed);
            state.on_top.store(on, Ordering::Relaxed);
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.set_always_on_top(on);
            }
        }
        "skin:folder" => reveal(&skins_dir(app)),
        "skin:reload" => {
            if let Ok(menu) = build_menu(app) {
                let _ = app.set_menu(menu);
            }
            let _ = app.emit_to("main", "menu", id);
        }
        other => {
            let _ = app.emit_to("main", "menu", other);
        }
    }
}

// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Shared::default())
        .invoke_handler(tauri::generate_handler![
            ytm_state,
            ytm_vis,
            ytm_command,
            toggle_library,
            set_hit_regions,
            set_pointer_captured,
            minimize_player,
            quit_app,
            user_skins,
            read_user_skin,
            open_skins_folder,
            set_always_on_top,
            debug_log,
        ])
        .menu(build_menu)
        .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
        .setup(|app| {
            let handle = app.handle().clone();
            build_library(&handle)?;
            let overlay = build_overlay(&handle)?;
            overlay.show()?;
            hit_test_loop(handle);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building YTAmp")
        .run(|app, event| {
            // Clicking the Dock icon brings a minimized Winamp back.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.unminimize();
                    let _ = main.show();
                    let _ = main.set_focus();
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}
