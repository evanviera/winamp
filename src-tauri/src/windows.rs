use crate::{data_dir, State};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize,
    TitleBarStyle, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
struct Frame {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) enum Side {
    Left,
    Right,
}

#[derive(Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Layout {
    player: Option<Frame>,
    queue: Option<Frame>,
    library: Option<Frame>,
    pub(crate) queue_visible: bool,
    pub(crate) dock_side: Option<Side>,
    pub(crate) theme: String,
    pub(crate) selected_skin: Option<String>,
    #[serde(skip)]
    pub(crate) imported_skin: Option<String>,
    #[serde(skip)]
    pub(crate) skin_revision: u64,
    #[serde(skip)]
    queue_placed: Option<PhysicalPosition<i32>>,
    #[serde(skip)]
    queue_moved: Option<Instant>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            player: None,
            queue: None,
            library: None,
            queue_visible: false,
            dock_side: Some(Side::Right),
            theme: "amber".into(),
            selected_skin: None,
            imported_skin: None,
            skin_revision: 0,
            queue_placed: None,
            queue_moved: None,
        }
    }
}

pub(crate) fn load(app: &AppHandle) {
    if let Ok(bytes) = fs::read(data_dir(app).join("layout.json")) {
        if let Ok(layout) = serde_json::from_slice(&bytes) {
            *app.state::<State>().layout.lock().unwrap() = layout;
        }
    }
}

pub(crate) fn save(app: &AppHandle) {
    let state = app.state::<State>();
    let layout = state.layout.lock().unwrap();
    let directory = data_dir(app);
    let temporary = directory.join("layout.tmp");
    if let Ok(bytes) = serde_json::to_vec_pretty(&*layout) {
        if fs::create_dir_all(&directory).is_ok() && fs::write(&temporary, bytes).is_ok() {
            let _ = fs::rename(temporary, directory.join("layout.json"));
        }
    }
}

pub(crate) fn restore(
    app: &AppHandle,
    window: &WebviewWindow,
    minimum: LogicalSize<f64>,
) -> tauri::Result<()> {
    let state = app.state::<State>();
    let frame = {
        let layout = state.layout.lock().unwrap();
        match window.label() {
            "player" => layout.player,
            "queue" => layout.queue,
            "library" => layout.library,
            _ => None,
        }
    };
    let Some(frame) = frame else {
        return window.center();
    };
    let monitors = window.available_monitors()?;
    let monitor = monitors.iter().find(|monitor| {
        let area = monitor.work_area();
        let center_x = i64::from(frame.x) + i64::from(frame.width / 2);
        let center_y = i64::from(frame.y) + i64::from(frame.height / 2);
        center_x >= i64::from(area.position.x)
            && center_x < i64::from(area.position.x) + i64::from(area.size.width)
            && center_y >= i64::from(area.position.y)
            && center_y < i64::from(area.position.y) + i64::from(area.size.height)
    });
    let Some(monitor) = monitor else {
        return window.center();
    };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let minimum: PhysicalSize<u32> = minimum.to_physical(scale);
    let width = frame
        .width
        .clamp(minimum.width.min(area.size.width), area.size.width);
    let height = frame
        .height
        .clamp(minimum.height.min(area.size.height), area.size.height);
    let x = frame.x.clamp(
        area.position.x,
        area.position.x + (area.size.width - width) as i32,
    );
    let y = frame.y.clamp(
        area.position.y,
        area.position.y + (area.size.height - height) as i32,
    );
    // Use the target display's scale even if the window still sits on another display.
    window.set_position(PhysicalPosition::new(x, y).to_logical::<f64>(scale))?;
    window.set_size(PhysicalSize::new(width, height).to_logical::<f64>(scale))
}

fn local_window(app: &AppHandle, label: &str) -> tauri::Result<WebviewWindow> {
    if let Some(window) = app.get_webview_window(label) {
        return Ok(window);
    }
    let (title, page, width, height, min_width, min_height) = if label == "queue" {
        ("Sideband Queue", "queue.html", 338.0, 390.0, 284.0, 236.0)
    } else {
        ("Sideband", "index.html", 446.0, 280.0, 378.0, 266.0)
    };
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title(title)
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(LogicalPosition::new(12.0, 15.0))
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .max_inner_size(800.0, if label == "queue" { 950.0 } else { 500.0 })
        .maximizable(false)
        .visible(false)
        .build()?;
    restore(app, &window, LogicalSize::new(min_width, min_height))?;
    Ok(window)
}

fn show(window: &WebviewWindow) -> Result<(), String> {
    window
        .show()
        .and_then(|_| window.unminimize())
        .and_then(|_| window.set_focus())
        .map_err(|error| error.to_string())
}

pub(crate) fn show_player(app: &AppHandle) -> Result<(), String> {
    let player = local_window(app, "player").map_err(|error| error.to_string())?;
    let queue_visible = app.state::<State>().layout.lock().unwrap().queue_visible;
    if queue_visible {
        let queue = local_window(app, "queue").map_err(|error| error.to_string())?;
        place_queue(app);
        let _ = queue.show();
    }
    show(&player)
}

pub(crate) fn toggle_queue(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<State>();
    if app
        .get_webview_window("queue")
        .is_some_and(|window| window.is_visible().unwrap_or(false))
    {
        hide(app, "queue");
        return Ok(());
    }
    let queue = local_window(app, "queue").map_err(|error| error.to_string())?;
    state.layout.lock().unwrap().queue_visible = true;
    place_queue(app);
    show(&queue)?;
    save(app);
    Ok(())
}

pub(crate) fn hide(app: &AppHandle, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.hide();
    }
    if label == "queue" {
        app.state::<State>().layout.lock().unwrap().queue_visible = false;
    } else if label == "player" {
        if let Some(queue) = app.get_webview_window("queue") {
            let _ = queue.hide();
        }
    }
    save(app);
}

pub(crate) fn toggle_dock(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<State>();
    let mut layout = state.layout.lock().unwrap();
    layout.dock_side = if layout.dock_side.is_some() {
        None
    } else {
        Some(Side::Right)
    };
    layout.queue_moved = None;
    drop(layout);
    place_queue(app);
    save(app);
    Ok(())
}

fn frame(window: &WebviewWindow) -> Option<Frame> {
    let position = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    Some(Frame {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    })
}

pub(crate) fn changed(app: &AppHandle, label: &str) {
    if !matches!(label, "player" | "queue" | "library") {
        return;
    }
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    let Some(frame) = frame(&window) else { return };
    if window.is_maximized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
        return;
    }
    let state = app.state::<State>();
    {
        let mut layout = state.layout.lock().unwrap();
        match label {
            "player" => layout.player = Some(frame),
            "queue" => {
                if layout
                    .queue
                    .is_some_and(|old| old.x != frame.x || old.y != frame.y)
                    && layout.queue_placed != Some(PhysicalPosition::new(frame.x, frame.y))
                    && window.is_visible().unwrap_or(false)
                {
                    layout.queue_moved = Some(Instant::now());
                }
                layout.queue = Some(frame);
            }
            "library" => layout.library = Some(frame),
            _ => {}
        }
    }
    if label == "player" {
        place_queue(app);
    }
}

fn place_queue(app: &AppHandle) {
    let state = app.state::<State>();
    let side = {
        let layout = state.layout.lock().unwrap();
        if layout.queue_moved.is_some() {
            return;
        }
        layout.dock_side
    };
    let Some(side) = side else { return };
    let Some(player) = app.get_webview_window("player") else {
        return;
    };
    let Some(queue) = app.get_webview_window("queue") else {
        return;
    };
    let (Some(player_frame), Some(queue_frame), Ok(Some(monitor))) =
        (frame(&player), frame(&queue), player.current_monitor())
    else {
        return;
    };
    let area = monitor.work_area();
    let gap = (8.0 * monitor.scale_factor()).round() as i32;
    let left = player_frame.x - queue_frame.width as i32 - gap;
    let right = player_frame.x + player_frame.width as i32 + gap;
    let max_x = area.position.x + area.size.width.saturating_sub(queue_frame.width) as i32;
    let x = match side {
        Side::Right if right <= max_x => right,
        Side::Left if left >= area.position.x => left,
        Side::Right if left >= area.position.x => left,
        Side::Left if right <= max_x => right,
        _ => return,
    };
    let max_y = area.position.y + area.size.height.saturating_sub(queue_frame.height) as i32;
    let position = PhysicalPosition::new(x, player_frame.y.clamp(area.position.y, max_y));
    if (queue_frame.x, queue_frame.y) != (position.x, position.y) {
        state.layout.lock().unwrap().queue_placed = Some(position);
        let _ = queue.set_position(position);
    }
}

pub(crate) fn refresh(app: &AppHandle) {
    let state = app.state::<State>();
    let ready = state
        .layout
        .lock()
        .unwrap()
        .queue_moved
        .is_some_and(|time| time.elapsed() > Duration::from_millis(260));
    if !ready {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let state = handle.state::<State>();
        let mut layout = state.layout.lock().unwrap();
        let Some(moved_at) = layout.queue_moved else {
            return;
        };
        if moved_at.elapsed() < Duration::from_millis(260) {
            return;
        }
        layout.queue_moved = None;
        if let (Some(player), Some(queue)) = (layout.player, layout.queue) {
            let scale = handle
                .get_webview_window("player")
                .and_then(|window| window.scale_factor().ok())
                .unwrap_or(1.0);
            let threshold = (34.0 * scale) as i32;
            let close_y = (player.y - queue.y).abs() <= threshold;
            layout.dock_side =
                if close_y && (player.x + player.width as i32 - queue.x).abs() <= threshold {
                    Some(Side::Right)
                } else if close_y && (queue.x + queue.width as i32 - player.x).abs() <= threshold {
                    Some(Side::Left)
                } else {
                    None
                };
        }
        drop(layout);
        place_queue(&handle);
        save(&handle);
    });
}
