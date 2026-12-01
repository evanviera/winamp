//! Winamp: a Winamp 2 shell (rendered by Webamp) driving YouTube Music.
//!
//! Two webviews:
//! * `main`    – a transparent, borderless overlay the size of one display's work
//!               area. Webamp draws the classic windows inside it, so they can be
//!               dragged, docked and snapped exactly like the original. Areas with
//!               no Winamp window are click-through (see `hit_test_loop`). Dragging
//!               a Winamp window onto another display moves the overlay there.
//! * `library` – music.youtube.com in a normal window (the "Media Library").
//!               An injected adapter (`ytm-bridge.js`) reports playback state and
//!               runs the transport / EQ commands the Winamp UI sends.

mod audio;
mod firefox;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    AppHandle, Emitter, Manager, Monitor, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

const YTM_URL: &str = "https://music.youtube.com/";
const SIGN_IN_URL: &str =
    "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const BRIDGE_JS: &str = include_str!("ytm-bridge.js");

#[derive(Default)]
struct Shared {
    /// Rectangles (CSS px, relative to the overlay) that should receive the mouse.
    regions: Mutex<Vec<[f64; 4]>>,
    /// True while a mouse button is held inside a Winamp window (dragging).
    captured: AtomicBool,
    /// True while a Winamp window is being dragged by its title bar.
    window_drag: AtomicBool,
    /// The adapter's page session, to notice when YouTube Music (re)loads.
    bridge_session: Mutex<String>,
    on_top: AtomicBool,
    /// A Firefox sign-in watcher is running.
    watching_firefox: AtomicBool,
    firefox_installed: AtomicBool,
    settings: Mutex<Settings>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    /// Send Google sign-in to Firefox instead of the embedded webview.
    firefox_sign_in: bool,
    /// The library's session came from Firefox; refresh it from Firefox at launch.
    synced_from_firefox: bool,
    /// Process YouTube Music's audio through the Winamp equalizer (macOS).
    core_audio: bool,
    /// MilkDrop only cycles through presets written by Ryan Geiss.
    geiss_only: bool,
    /// Every skin's playlist uses the pixel-perfect AeomanicPixel font.
    pixel_font: bool,
    /// Playlists and albums in the Bookmarks menu.
    bookmarks: Vec<Bookmark>,
    /// YouTube Music's Autoplay: keep playing similar songs after the queue ends.
    autoplay: bool,
    /// The display the Winamp windows were last on.
    overlay_monitor: Option<MonitorKey>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct MonitorKey {
    name: Option<String>,
    x: i32,
    y: i32,
}

impl MonitorKey {
    fn of(m: &Monitor) -> Self {
        Self { name: m.name().cloned(), x: m.position().x, y: m.position().y }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Bookmark {
    title: String,
    playlist_id: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            firefox_sign_in: true,
            synced_from_firefox: false,
            core_audio: true,
            geiss_only: false,
            pixel_font: false,
            bookmarks: Vec::new(),
            autoplay: true,
            overlay_monitor: None,
        }
    }
}

fn settings_path(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir()).join("settings.json")
}

fn load_settings(app: &AppHandle) {
    let settings = fs::read(settings_path(app))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    *app.state::<Shared>().settings.lock().unwrap() = settings;
}

fn update_settings(app: &AppHandle, f: impl FnOnce(&mut Settings)) {
    let state = app.state::<Shared>();
    let mut settings = state.settings.lock().unwrap();
    f(&mut settings);
    let path = settings_path(app);
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&*settings) {
        let _ = fs::write(path, bytes);
    }
}

fn use_firefox(app: &AppHandle) -> bool {
    let state = app.state::<Shared>();
    state.firefox_installed.load(Ordering::Relaxed) && state.settings.lock().unwrap().firefox_sign_in
}

// ---------------------------------------------------------------------------
// Commands called by the YouTube Music adapter (remote origin, see capabilities)
// ---------------------------------------------------------------------------

#[tauri::command]
fn ytm_state(app: AppHandle, state: Value) {
    sync_autoplay(&app, &state);
    if let Some(audio) = app.try_state::<Arc<audio::Audio>>() {
        audio.note_ytm_state(&state);
    }
    let _ = app.emit_to("main", "ytm-state", state);
}

#[tauri::command]
fn ytm_vis(app: AppHandle, data: String) {
    let _ = app.emit_to("main", "ytm-vis", data);
}

/// The answer to a data request the overlay sent through `ytm_command`.
#[tauri::command]
fn ytm_result(app: AppHandle, id: String, ok: bool, data: Value) {
    let _ = app.emit_to("main", "ytm-result", serde_json::json!({ "id": id, "ok": ok, "data": data }));
}

/// Keeps YouTube Music's Autoplay switch and the Playback menu in agreement:
/// a freshly loaded page gets the saved setting, and flipping the switch
/// inside YouTube Music updates the setting (the adapter reports it as
/// `autoplayPref`).
fn sync_autoplay(app: &AppHandle, state: &Value) {
    let shared = app.state::<Shared>();
    if let Some(session) = state.get("session").and_then(Value::as_str) {
        let mut last = shared.bridge_session.lock().unwrap();
        if *last != session {
            *last = session.to_string();
            drop(last);
            let on = shared.settings.lock().unwrap().autoplay;
            let _ = ytm_command(app.clone(), "autoplay".into(), Some(Value::Bool(on)));
            return;
        }
    }
    let Some(pref) = state.get("autoplayPref").and_then(Value::as_bool) else {
        return;
    };
    if pref != shared.settings.lock().unwrap().autoplay {
        update_settings(app, |s| s.autoplay = pref);
        if let Ok(menu) = build_menu(app) {
            let _ = app.set_menu(menu);
        }
    }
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

/// Equalizer settings from the Winamp EQ window (slider values 0..=100).
#[tauri::command]
fn audio_params(app: AppHandle, on: bool, preamp: f32, bands: Vec<f32>, balance: f32) {
    if let Some(audio) = app.try_state::<Arc<audio::Audio>>() {
        audio.params.set(on, preamp, &bands, balance);
    }
}

#[tauri::command]
fn toggle_library(app: AppHandle, show: Option<bool>) {
    toggle_library_window(&app, show);
}

#[tauri::command]
fn set_hit_regions(state: tauri::State<'_, Shared>, rects: Vec<[f64; 4]>) {
    *state.regions.lock().unwrap() = rects;
}

/// `window_drag`: the button went down on a Winamp title bar, so the windows
/// may be dragged onto another display.
#[tauri::command]
fn set_pointer_captured(state: tauri::State<'_, Shared>, captured: bool, window_drag: Option<bool>) {
    state.captured.store(captured, Ordering::Relaxed);
    state.window_drag.store(captured && window_drag.unwrap_or(false), Ordering::Relaxed);
}

/// Double size: zoom the whole overlay page (see src/doubleSize.ts).
#[tauri::command]
fn set_overlay_zoom(app: AppHandle, zoom: f64) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.set_zoom(zoom.clamp(1.0, 3.0));
    }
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

/// Adds a playlist or album to the Bookmarks menu (no duplicates).
#[tauri::command]
fn add_bookmark(app: AppHandle, title: String, playlist_id: String) -> bool {
    let mut added = false;
    update_settings(&app, |s| {
        if !s.bookmarks.iter().any(|b| b.playlist_id == playlist_id) {
            s.bookmarks.push(Bookmark { title: title.clone(), playlist_id: playlist_id.clone() });
            added = true;
        }
    });
    if added {
        if let Ok(menu) = build_menu(&app) {
            let _ = app.set_menu(menu);
        }
    }
    added
}

/// Show the library on one of YouTube Music's own pages ("playlists") or
/// with its search box focused ("search").
fn open_in_library(app: &AppHandle, place: &str) {
    toggle_library_window(app, Some(true));
    let _ = ytm_command(app.clone(), "go".into(), Some(Value::String(place.into())));
}

fn play_playlist(app: &AppHandle, playlist_id: &str) {
    let _ = ytm_command(
        app.clone(),
        "playPlaylist".into(),
        Some(serde_json::json!({ "playlistId": playlist_id })),
    );
}

/// Overlay preferences kept on the Rust side (they drive menu check marks).
#[tauri::command]
fn vis_settings(state: tauri::State<Shared>) -> serde_json::Value {
    let settings = state.settings.lock().unwrap();
    serde_json::json!({ "geissOnly": settings.geiss_only, "pixelFont": settings.pixel_font })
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
// Sign-in through Firefox
// ---------------------------------------------------------------------------

/// Show (or with `None`, remove) a notice at the top of the library window.
fn library_banner(app: &AppHandle, text: Option<&str>) {
    if let Some(library) = app.get_webview_window("library") {
        let payload = serde_json::json!({ "cmd": "banner", "value": text });
        let _ = library.eval(&format!(
            "window.__ytampBridge && window.__ytampBridge.command({payload});"
        ));
    }
}

/// Copy Firefox's Google/YouTube session into the library webview.
/// Returns false when Firefox is not signed in to YouTube.
fn import_firefox_session(app: &AppHandle) -> Result<bool, String> {
    let profile = firefox::default_profile().ok_or("No Firefox profile found.")?;
    let cookies = firefox::read_cookies(&profile)?;
    if !firefox::is_signed_in(&cookies) {
        return Ok(false);
    }
    let library = app.get_webview_window("library").ok_or("library window missing")?;
    let mut failed = 0;
    for cookie in &cookies {
        if library.set_cookie(firefox::to_webview_cookie(cookie)).is_err() {
            failed += 1;
        }
    }
    if failed > 0 {
        eprintln!("[winamp] {failed} of {} Firefox cookies could not be set", cookies.len());
    }
    update_settings(app, |s| s.synced_from_firefox = true);
    Ok(true)
}

fn reload_library(app: &AppHandle) {
    if let Some(library) = app.get_webview_window("library") {
        let _ = library.navigate(YTM_URL.parse().expect("valid url"));
    }
}

/// Open Google sign-in in Firefox, then import the session as soon as Firefox
/// has one. Runs on a background thread.
fn sign_in_with_firefox(app: AppHandle, url: String) {
    thread::spawn(move || {
        let state = app.state::<Shared>();
        if state.watching_firefox.swap(true, Ordering::SeqCst) {
            return; // already waiting for a sign-in; don't open more tabs
        }
        if !firefox::open(&url) {
            state.watching_firefox.store(false, Ordering::SeqCst);
            library_banner(&app, Some("Could not open Firefox."));
            return;
        }
        library_banner(
            &app,
            Some("Sign in to YouTube in Firefox. Winamp picks up the sign-in automatically."),
        );
        // Wait up to ten minutes for Firefox to hold a YouTube session.
        let mut outcome = Err("Timed out waiting for the Firefox sign-in.".to_string());
        for _ in 0..300 {
            match import_firefox_session(&app) {
                Ok(true) => {
                    outcome = Ok(());
                    break;
                }
                Ok(false) => {}
                Err(e) => {
                    outcome = Err(e);
                    break;
                }
            }
            thread::sleep(Duration::from_secs(2));
        }
        state.watching_firefox.store(false, Ordering::SeqCst);
        match outcome {
            Ok(()) => {
                reload_library(&app);
                toggle_library_window(&app, Some(true));
            }
            Err(e) => library_banner(&app, Some(&e)),
        }
    });
}

fn import_now(app: AppHandle) {
    thread::spawn(move || match import_firefox_session(&app) {
        Ok(true) => reload_library(&app),
        Ok(false) => library_banner(
            &app,
            Some("Firefox is not signed in to YouTube. Use Account → Sign In with Firefox."),
        ),
        Err(e) => library_banner(&app, Some(&e)),
    });
}

fn sign_out(app: AppHandle) {
    thread::spawn(move || {
        update_settings(&app, |s| s.synced_from_firefox = false);
        if let Some(library) = app.get_webview_window("library") {
            for cookie in library.cookies().unwrap_or_default() {
                let domain = cookie.domain().unwrap_or("").to_string();
                let ours = ["youtube.com", "google.com"]
                    .iter()
                    .any(|d| domain == *d || domain.ends_with(&format!(".{d}")));
                if ours {
                    // The domain getter drops the leading dot, so a domain
                    // cookie (".youtube.com") is only matched with the extra
                    // dot added back (see firefox::to_webview_cookie).
                    let mut dotted = cookie.clone();
                    dotted.set_domain(format!("..{domain}"));
                    let _ = library.delete_cookie(dotted);
                    let _ = library.delete_cookie(cookie);
                }
            }
        }
        reload_library(&app);
    });
}

/// Google sign-in pages that should open in Firefox instead.
fn is_google_sign_in(url: &tauri::Url) -> bool {
    url.host_str() == Some("accounts.google.com")
        && ["/ServiceLogin", "/signin", "/v3/signin", "/AccountChooser", "/InteractiveLogin", "/AddSession"]
            .iter()
            .any(|p| url.path().starts_with(p))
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
        .title("Winamp")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .accept_first_mouse(true)
        .disable_drag_drop_handler()
        .visible(false);

    // Cover the work area (no menu bar or dock) of the display Winamp was last on.
    if let Some(monitor) = startup_monitor(app) {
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

/// The display Winamp was on when it last quit, if it is still connected;
/// otherwise the primary display.
fn startup_monitor(app: &AppHandle) -> Option<Monitor> {
    let saved = app.state::<Shared>().settings.lock().unwrap().overlay_monitor.clone();
    if let (Some(saved), Ok(monitors)) = (saved, app.available_monitors()) {
        let at = |m: &&Monitor| m.position().x == saved.x && m.position().y == saved.y;
        let named = |m: &&Monitor| saved.name.is_some() && m.name() == saved.name.as_ref();
        let found = monitors
            .iter()
            .find(|m| at(m) && named(m))
            .or_else(|| monitors.iter().find(at))
            .or_else(|| monitors.iter().find(named));
        if let Some(m) = found {
            return Some(m.clone());
        }
    }
    app.primary_monitor().ok().flatten()
}

/// Cover `monitor`'s work area with the overlay. Webamp keeps its windows'
/// positions relative to the overlay, so windows that are not being dragged
/// come along to the same spot on the new display.
fn place_overlay(window: &WebviewWindow, monitor: &Monitor) {
    let area = monitor.work_area();
    // On macOS every coordinate is in points, converted with each display's
    // own scale factor; logical values stay exact across mixed displays.
    #[cfg(target_os = "macos")]
    {
        let scale = monitor.scale_factor();
        // Size first: AppKit keeps the bottom-left corner when resizing.
        let _ = window.set_size(area.size.to_logical::<f64>(scale));
        let _ = window.set_position(area.position.to_logical::<f64>(scale));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window.set_size(area.size);
        let _ = window.set_position(area.position);
    }
}

/// The global cursor position in the units `monitor_from_point` takes
/// (points on macOS, physical pixels elsewhere).
fn cursor_point(app: &AppHandle, primary_scale: f64) -> Option<(f64, f64)> {
    let cursor = app.cursor_position().ok()?;
    if cfg!(target_os = "macos") {
        // tao reports the cursor scaled by the primary display's factor.
        Some((cursor.x / primary_scale, cursor.y / primary_scale))
    } else {
        Some((cursor.x, cursor.y))
    }
}

/// The cursor relative to the overlay, in CSS pixels.
fn cursor_in_overlay(app: &AppHandle, main: &WebviewWindow, primary_scale: f64) -> Option<(f64, f64)> {
    let (x, y) = cursor_point(app, primary_scale)?;
    let origin = main.inner_position().ok()?;
    let scale = main.scale_factor().ok()?;
    if cfg!(target_os = "macos") {
        Some((x - origin.x as f64 / scale, y - origin.y as f64 / scale))
    } else {
        Some(((x - origin.x as f64) / scale, (y - origin.y as f64) / scale))
    }
}

/// While a Winamp window is dragged across to another display, move the
/// overlay to that display. The drag carries on seamlessly: Webamp works out
/// window positions from mouse movement, and the mouse's overlay coordinates
/// shift by exactly the overlay's own move.
fn follow_drag_to_monitor(app: &AppHandle, main: &WebviewWindow, primary_scale: f64) {
    let Some((x, y)) = cursor_point(app, primary_scale) else {
        return;
    };
    let (Ok(Some(target)), Ok(Some(current))) = (app.monitor_from_point(x, y), main.current_monitor()) else {
        return;
    };
    if target.position() == current.position() && target.size() == current.size() {
        return;
    }
    place_overlay(main, &target);
    let key = MonitorKey::of(&target);
    update_settings(app, |s| s.overlay_monitor = Some(key));
}

fn build_library(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    // `WINAMP_START_URL` (debug builds only) opens a specific YouTube Music page.
    let start = std::env::var("WINAMP_START_URL")
        .ok()
        .filter(|u| cfg!(debug_assertions) && u.starts_with("https://music.youtube.com/"))
        .unwrap_or_else(|| YTM_URL.to_string());
    // When the session came from Firefox, refresh it from Firefox before the
    // first page load (Google rotates session cookies over time).
    let resync = use_firefox(app) && app.state::<Shared>().settings.lock().unwrap().synced_from_firefox;
    let first_url = if resync { "about:blank".to_string() } else { start.clone() };
    let nav_app = app.clone();
    let mut builder = WebviewWindowBuilder::new(
        app,
        "library",
        WebviewUrl::External(first_url.parse().expect("valid url")),
    )
    .title("Winamp Library — YouTube Music")
    .min_inner_size(640.0, 420.0)
    .visible(false)
    .initialization_script(BRIDGE_JS)
    // wry calls this for every frame, so it must never block or redirect
    // ordinary iframes; it only diverts Google sign-in to Firefox.
    .on_navigation(move |url| {
        if is_google_sign_in(url) && use_firefox(&nav_app) {
            sign_in_with_firefox(nav_app.clone(), url.to_string());
            return false;
        }
        true
    })
    .on_new_window({
        let app = app.clone();
        move |url, _features| {
            if is_google_sign_in(&url) && use_firefox(&app) {
                sign_in_with_firefox(app.clone(), url.to_string());
            } else if url.scheme() == "https" || url.scheme() == "http" {
                reveal_url(url.as_str());
            }
            tauri::webview::NewWindowResponse::Deny
        }
    });

    // First launch puts Winamp at the top left (see main.ts); the library sits
    // to its right, on the same display.
    builder = match startup_monitor(app) {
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
    if resync {
        let app = app.clone();
        let library = window.clone();
        thread::spawn(move || {
            if let Err(e) = import_firefox_session(&app) {
                eprintln!("[winamp] Firefox session refresh failed: {e}");
            }
            if let Ok(url) = start.parse() {
                let _ = library.navigate(url);
            }
        });
    }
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

/// The overlay is as big as the display, but only the Winamp windows should be
/// clickable. Poll the cursor and toggle "ignore cursor events" so clicks on
/// empty areas fall through to whatever is underneath.
fn hit_test_loop(app: AppHandle) {
    thread::spawn(move || {
        let mut ignoring: Option<bool> = None;
        let mut primary_scale = 1.0;
        let mut tick: u32 = 0;
        loop {
            thread::sleep(Duration::from_millis(16));
            let Some(main) = app.get_webview_window("main") else {
                continue;
            };
            // Displays can come and go; refresh the primary scale now and then.
            if tick % 120 == 0 {
                if let Ok(Some(primary)) = app.primary_monitor() {
                    primary_scale = primary.scale_factor();
                }
            }
            tick = tick.wrapping_add(1);
            let state = app.state::<Shared>();
            if state.window_drag.load(Ordering::Relaxed) && tick % 3 == 0 {
                follow_drag_to_monitor(&app, &main, primary_scale);
            }
            let inside = if state.captured.load(Ordering::Relaxed) {
                true
            } else {
                let Some((x, y)) = cursor_in_overlay(&app, &main, primary_scale) else {
                    continue;
                };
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
        "Winamp",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About Winamp"), None)?,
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
            &MenuItem::with_id(app, "playlist:load", "Load Playlist…", true, Some("CmdOrCtrl+O"))?,
            &MenuItem::with_id(app, "playlist:jump", "Jump to File…", true, Some("CmdOrCtrl+J"))?,
            &PredefinedMenuItem::separator(app)?,
            &CheckMenuItem::with_id(
                app,
                "pb:autoplay",
                "Autoplay Similar Songs After Playlist",
                true,
                app.state::<Shared>().settings.lock().unwrap().autoplay,
                Some("CmdOrCtrl+Shift+A"),
            )?,
            &PredefinedMenuItem::separator(app)?,
            // Space also plays/pauses (in Winamp, and natively in YouTube Music).
            // These work from any Winamp window, the library included; inside a
            // text field, the field keeps its own ⌘-arrow editing keys.
            &MenuItem::with_id(app, "pb:toggle", "Play/Pause", true, None::<&str>)?,
            &MenuItem::with_id(app, "pb:stop", "Stop", true, Some("CmdOrCtrl+."))?,
            &MenuItem::with_id(app, "pb:next", "Next Track", true, Some("CmdOrCtrl+Right"))?,
            &MenuItem::with_id(app, "pb:previous", "Previous Track", true, Some("CmdOrCtrl+Left"))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "pb:forward", "Skip Ahead 10 Seconds", true, Some("Alt+CmdOrCtrl+Right"))?,
            &MenuItem::with_id(app, "pb:back", "Skip Back 10 Seconds", true, Some("Alt+CmdOrCtrl+Left"))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "pb:volup", "Volume Up", true, Some("CmdOrCtrl+Up"))?,
            &MenuItem::with_id(app, "pb:voldown", "Volume Down", true, Some("CmdOrCtrl+Down"))?,
        ],
    )?;
    let skins = build_skins_menu(app)?;
    let bookmarks = build_bookmarks_menu(app)?;
    let geiss_only = app.state::<Shared>().settings.lock().unwrap().geiss_only;
    let vis = Submenu::with_items(
        app,
        "Visualization",
        true,
        &[
            &MenuItem::with_id(app, "vis:milkdrop", "MilkDrop", true, Some("CmdOrCtrl+Shift+K"))?,
            &MenuItem::with_id(app, "vis:desktop", "MilkDrop on Desktop", true, None::<&str>)?,
            &MenuItem::with_id(app, "vis:fullscreen", "MilkDrop Full Screen", true, Some("CmdOrCtrl+Shift+F"))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "vis:next", "Next Preset", true, Some("CmdOrCtrl+Shift+]"))?,
            &MenuItem::with_id(app, "vis:previous", "Previous Preset", true, Some("CmdOrCtrl+Shift+["))?,
            &MenuItem::with_id(app, "vis:random", "Random Preset", true, None::<&str>)?,
            &MenuItem::with_id(app, "vis:list", "Preset List…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &CheckMenuItem::with_id(app, "vis:geiss", "Geiss Presets Only", true, geiss_only, None::<&str>)?,
        ],
    )?;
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
            &CheckMenuItem::with_id(
                app,
                "win:coreaudio",
                "Real Equalizer and Visualizer",
                cfg!(target_os = "macos"),
                cfg!(target_os = "macos") && app.state::<Shared>().settings.lock().unwrap().core_audio,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::minimize(app, None)?,
        ],
    )?;
    let use_ff = app.state::<Shared>().settings.lock().unwrap().firefox_sign_in;
    let has_ff = app.state::<Shared>().firefox_installed.load(Ordering::Relaxed);
    let account = Submenu::with_items(
        app,
        "Account",
        true,
        &[
            &MenuItem::with_id(app, "acct:firefox", "Sign In with Firefox…", has_ff, None::<&str>)?,
            &MenuItem::with_id(app, "acct:import", "Import Sign-In from Firefox Now", has_ff, None::<&str>)?,
            &CheckMenuItem::with_id(app, "acct:usefirefox", "Use Firefox for Google Sign-In", has_ff, use_ff && has_ff, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "acct:signout", "Sign Out of YouTube Music", true, None::<&str>)?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &edit, &playback, &bookmarks, &skins, &vis, &account, &window])
}

/// Winamp 2's Bookmarks menu: one click plays a playlist or album.
fn build_bookmarks_menu(app: &AppHandle) -> tauri::Result<Submenu<tauri::Wry>> {
    let menu = Submenu::new(app, "Bookmarks", true)?;
    let bookmarks = app.state::<Shared>().settings.lock().unwrap().bookmarks.clone();
    if bookmarks.is_empty() {
        menu.append(&MenuItem::new(app, "(no bookmarks)", false, None::<&str>)?)?;
    }
    for (i, b) in bookmarks.iter().enumerate() {
        menu.append(&MenuItem::with_id(app, format!("bm:play:{i}"), &b.title, true, None::<&str>)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "bm:add", "Bookmark Current Playlist", true, Some("CmdOrCtrl+B"))?)?;
    menu.append(&MenuItem::with_id(app, "playlist:load", "Load Playlist…", true, None::<&str>)?)?;
    let remove = Submenu::new(app, "Remove Bookmark", !bookmarks.is_empty())?;
    for (i, b) in bookmarks.iter().enumerate() {
        remove.append(&MenuItem::with_id(app, format!("bm:remove:{i}"), &b.title, true, None::<&str>)?)?;
    }
    menu.append(&remove)?;
    Ok(menu)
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
    let pixel_font = app.state::<Shared>().settings.lock().unwrap().pixel_font;
    menu.append(&CheckMenuItem::with_id(
        app,
        "skin:pixelfont",
        "Pixel-Perfect Playlist Font",
        true,
        pixel_font,
        None::<&str>,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "skin:folder", "Open Skins Folder", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "skin:reload", "Rescan Skins Folder", true, None::<&str>)?)?;
    Ok(menu)
}

fn handle_menu(app: &AppHandle, id: &str) {
    if let Some(n) = id.strip_prefix("bm:play:").and_then(|n| n.parse::<usize>().ok()) {
        let bookmark = app.state::<Shared>().settings.lock().unwrap().bookmarks.get(n).cloned();
        if let Some(b) = bookmark {
            play_playlist(app, &b.playlist_id);
        }
        return;
    }
    if let Some(n) = id.strip_prefix("bm:remove:").and_then(|n| n.parse::<usize>().ok()) {
        update_settings(app, |s| {
            if n < s.bookmarks.len() {
                s.bookmarks.remove(n);
            }
        });
        if let Ok(menu) = build_menu(app) {
            let _ = app.set_menu(menu);
        }
        return;
    }
    match id {
        "win:library" => toggle_library_window(app, None),
        "playlist:load" => open_in_library(app, "playlists"),
        "playlist:jump" => open_in_library(app, "search"),
        "pb:autoplay" => {
            update_settings(app, |s| s.autoplay = !s.autoplay);
            let on = app.state::<Shared>().settings.lock().unwrap().autoplay;
            let _ = ytm_command(app.clone(), "autoplay".into(), Some(Value::Bool(on)));
            if let Ok(menu) = build_menu(app) {
                let _ = app.set_menu(menu);
            }
        }
        "win:ontop" => {
            let state = app.state::<Shared>();
            let on = !state.on_top.load(Ordering::Relaxed);
            state.on_top.store(on, Ordering::Relaxed);
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.set_always_on_top(on);
            }
        }
        "skin:folder" => reveal(&skins_dir(app)),
        "acct:firefox" => sign_in_with_firefox(app.clone(), SIGN_IN_URL.to_string()),
        "acct:import" => import_now(app.clone()),
        "acct:signout" => sign_out(app.clone()),
        "win:coreaudio" => {
            update_settings(app, |s| s.core_audio = !s.core_audio);
            let on = app.state::<Shared>().settings.lock().unwrap().core_audio;
            if let Some(audio) = app.try_state::<Arc<audio::Audio>>() {
                audio.set_enabled(on);
            }
            if let Ok(menu) = build_menu(app) {
                let _ = app.set_menu(menu);
            }
        }
        "skin:pixelfont" => {
            update_settings(app, |s| s.pixel_font = !s.pixel_font);
            let on = app.state::<Shared>().settings.lock().unwrap().pixel_font;
            let _ = app.emit_to("main", "menu", if on { "skin:pixelfont:on" } else { "skin:pixelfont:off" });
            if let Ok(menu) = build_menu(app) {
                let _ = app.set_menu(menu);
            }
        }
        "vis:geiss" => {
            update_settings(app, |s| s.geiss_only = !s.geiss_only);
            let on = app.state::<Shared>().settings.lock().unwrap().geiss_only;
            let _ = app.emit_to("main", "menu", if on { "vis:geiss:on" } else { "vis:geiss:off" });
            if let Ok(menu) = build_menu(app) {
                let _ = app.set_menu(menu);
            }
        }
        "acct:usefirefox" => {
            update_settings(app, |s| s.firefox_sign_in = !s.firefox_sign_in);
            if let Ok(menu) = build_menu(app) {
                let _ = app.set_menu(menu);
            }
        }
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
            ytm_result,
            ytm_command,
            vis_settings,
            add_bookmark,
            toggle_library,
            set_hit_regions,
            set_pointer_captured,
            minimize_player,
            quit_app,
            user_skins,
            read_user_skin,
            open_skins_folder,
            set_always_on_top,
            set_overlay_zoom,
            debug_log,
            audio_params,
        ])
        .menu(|app| {
            let state = app.state::<Shared>();
            state.firefox_installed.store(firefox::installed(), Ordering::Relaxed);
            load_settings(app);
            build_menu(app)
        })
        .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
        .setup(|app| {
            let handle = app.handle().clone();
            build_library(&handle)?;
            let overlay = build_overlay(&handle)?;
            overlay.show()?;
            hit_test_loop(handle.clone());
            let core_audio = app.state::<Shared>().settings.lock().unwrap().core_audio;
            let engine = Arc::new(audio::Audio::new(core_audio));
            app.manage(engine.clone());
            engine.start(handle);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Winamp")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(audio) = app.try_state::<Arc<audio::Audio>>() {
                    audio.shutdown();
                }
            }
            // Clicking the Dock icon brings a minimized Winamp back.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.unminimize();
                    let _ = main.show();
                    let _ = main.set_focus();
                }
            }

        });
}
