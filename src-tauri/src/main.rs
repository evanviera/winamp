#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod dock;
mod music;
mod skins;
mod windows;

use serde::Serialize;
use std::{path::PathBuf, sync::Mutex, time::Duration};
use tauri::{
    menu::{MenuBuilder, SubmenuBuilder},
    AppHandle, Manager, RunEvent, Theme, WebviewWindow, WindowEvent,
};

use music::{MusicConnection, Playback};
use windows::Layout;

#[derive(Default)]
struct State {
    layout: Mutex<Layout>,
    music: Mutex<MusicConnection>,
    skin: Mutex<Option<skins::Skin>>,
    notice: Mutex<Option<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    playback: Playback,
    queue_visible: bool,
    docked: bool,
    theme: String,
    skin: Option<String>,
    selected_skin: Option<String>,
    imported_skin: Option<String>,
    skin_revision: u64,
    notice: Option<String>,
}

fn local(window: &WebviewWindow) -> Result<(), String> {
    if matches!(window.label(), "player" | "queue")
        && window
            .url()
            .is_ok_and(|url| url.scheme() == "tauri" && url.host_str() == Some("localhost"))
    {
        return Ok(());
    }
    Err("This command is available in the player and queue windows.".into())
}

#[tauri::command]
fn snapshot(window: WebviewWindow) -> Result<Snapshot, String> {
    local(&window)?;
    let state = window.state::<State>();
    let layout = state.layout.lock().unwrap();
    let snapshot = Snapshot {
        playback: state.music.lock().unwrap().playback.clone(),
        queue_visible: layout.queue_visible,
        docked: layout.dock_side.is_some(),
        theme: layout.theme.clone(),
        skin: state
            .skin
            .lock()
            .unwrap()
            .as_ref()
            .map(|skin| skin.name.clone()),
        selected_skin: layout.selected_skin.clone(),
        imported_skin: layout.imported_skin.clone(),
        skin_revision: layout.skin_revision,
        notice: state.notice.lock().unwrap().clone(),
    };
    Ok(snapshot)
}

#[tauri::command]
fn skin_art(window: WebviewWindow) -> Result<Option<skins::Skin>, String> {
    local(&window)?;
    Ok(window.state::<State>().skin.lock().unwrap().clone())
}

#[tauri::command]
fn skin_catalog(window: WebviewWindow) -> Result<&'static [skins::BundledSkin], String> {
    local(&window)?;
    Ok(skins::catalog())
}

#[tauri::command]
fn player_action(window: WebviewWindow, action: String, value: Option<f64>) -> Result<(), String> {
    local(&window)?;
    dispatch(window.app_handle(), &action, value)
}

fn dispatch(app: &AppHandle, action: &str, value: Option<f64>) -> Result<(), String> {
    match action {
        "player" => windows::show_player(app),
        "library" => music::open_library(app),
        "reload-library" => music::reload(app),
        "queue" => windows::toggle_queue(app),
        "dock" => windows::toggle_dock(app),
        "theme" => {
            let state = app.state::<State>();
            let mut layout = state.layout.lock().unwrap();
            layout.theme = match layout.theme.as_str() {
                "amber" => "mint",
                "mint" => "ice",
                _ => "amber",
            }
            .into();
            drop(layout);
            windows::save(app);
            Ok(())
        }
        "import-skin" => {
            skins::pick(app);
            Ok(())
        }
        "default-skin" => skins::select(app, "sideband"),
        "browser" => music::open_browser("https://music.youtube.com/"),
        "previous" | "next" | "toggle" | "play" | "pause" | "stop" | "seek" | "volume"
        | "shuffle" | "repeat" | "select" => music::command(app, action, value),
        _ => match action.strip_prefix("skin:") {
            Some(id) => skins::select(app, id),
            None => Err("Unknown player action.".into()),
        },
    }
}

fn data_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("application data directory")
}

fn menu(app: &AppHandle) -> tauri::Result<()> {
    let application = SubmenuBuilder::new(app, "Sideband")
        .about(None)
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let playback = SubmenuBuilder::new(app, "Playback")
        .text("toggle", "Play / Pause")
        .text("previous", "Previous Track")
        .text("next", "Next Track")
        .separator()
        .text("shuffle", "Shuffle")
        .text("repeat", "Cycle Repeat")
        .build()?;
    let view = SubmenuBuilder::new(app, "View")
        .item(&tauri::menu::MenuItem::with_id(
            app,
            "library",
            "YouTube Music Library",
            true,
            Some("CmdOrCtrl+L"),
        )?)
        .item(&tauri::menu::MenuItem::with_id(
            app,
            "queue",
            "Toggle Queue",
            true,
            Some("CmdOrCtrl+J"),
        )?)
        .text("reload-library", "Reload YouTube Music")
        .text("dock", "Dock / Undock Queue")
        .text("player", "Show Player")
        .separator()
        .text("browser", "Open YouTube Music in Browser")
        .build()?;
    let mut defaults = SubmenuBuilder::new(app, "Winamp Defaults");
    let mut community = SubmenuBuilder::new(app, "Community Classics");
    for skin in skins::catalog() {
        let id = format!("skin:{}", skin.id);
        let label = skin.menu_label();
        if skin.is_default {
            defaults = defaults.text(id, label);
        } else {
            community = community.text(id, label);
        }
    }
    let skins = SubmenuBuilder::new(app, "Skins")
        .text("default-skin", "Use Sideband Skin")
        .separator()
        .item(&defaults.build()?)
        .item(&community.build()?)
        .separator()
        .text("import-skin", "Import Winamp Skin…")
        .text("theme", "Cycle Sideband Palette")
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .close_window()
        .build()?;
    window.set_as_windows_menu_for_nsapp()?;
    app.set_menu(
        MenuBuilder::new(app)
            .items(&[&application, &playback, &view, &skins, &window])
            .build()?,
    )?;
    Ok(())
}

fn main() {
    let application = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            let _ = windows::show_player(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(State::default())
        .invoke_handler(tauri::generate_handler![
            snapshot,
            skin_art,
            skin_catalog,
            player_action
        ])
        .on_menu_event(|app, event| {
            let _ = dispatch(app, event.id().as_ref(), None);
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. }
                if matches!(window.label(), "player" | "queue" | "library") =>
            {
                api.prevent_close();
                windows::hide(window.app_handle(), window.label());
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                windows::changed(window.app_handle(), window.label());
            }
            _ => {}
        })
        .setup(|app| {
            app.set_theme(Some(Theme::Dark));
            let handle = app.handle();
            windows::load(handle);
            skins::restore(handle);
            menu(handle)?;
            #[cfg(target_os = "macos")]
            dock::install()?;
            windows::show_player(handle)?;
            let handle = handle.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(450));
                music::refresh(&handle);
                windows::refresh(&handle);
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("could not initialize Sideband");

    application.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            let _ = windows::show_player(app);
        }
        RunEvent::ExitRequested { .. } => windows::save(app),
        _ => {}
    });
}
