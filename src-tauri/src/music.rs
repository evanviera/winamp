use crate::{windows, State};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, LogicalSize, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

const HOME: &str = "https://music.youtube.com/";
const BRIDGE: &str = include_str!("youtube-music.js");
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Default)]
pub(crate) struct MusicConnection {
    pub(crate) playback: Playback,
    page_loaded: bool,
    loading_since: Option<Instant>,
    pending_poll: Option<Instant>,
}

impl MusicConnection {
    fn begin_poll(&mut self, now: Instant) -> Option<Instant> {
        if self.playback.status == "loading"
            && self
                .loading_since
                .is_some_and(|start| now.duration_since(start) >= CONNECT_TIMEOUT)
        {
            self.playback.status = "error".into();
        }

        if !self.page_loaded
            || self
                .pending_poll
                .is_some_and(|start| now.duration_since(start) < POLL_TIMEOUT)
        {
            return None;
        }
        self.pending_poll = Some(now);
        Some(now)
    }

    fn finish_poll(&mut self, poll: Instant, playback: Option<Playback>) {
        if self.pending_poll != Some(poll) {
            return;
        }
        self.pending_poll = None;
        let Some(playback) = playback else { return };
        if playback.status == "loading" && self.playback.status == "error" {
            return;
        }
        if playback.status != "loading" {
            self.loading_since = None;
        }
        self.playback = playback;
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Playback {
    pub status: String,
    title: String,
    artist: String,
    art: String,
    playing: bool,
    ad: bool,
    position: f64,
    duration: f64,
    volume: u8,
    previous: bool,
    next: bool,
    seek: bool,
    can_play: bool,
    can_volume: bool,
    can_shuffle: bool,
    shuffled: bool,
    can_repeat: bool,
    repeat: String,
    queue: Vec<QueueEntry>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct QueueEntry {
    title: String,
    artist: String,
    art: String,
    active: bool,
}

fn is_music(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some("music.youtube.com") && url.port().is_none()
}

fn is_account(url: &Url) -> bool {
    if url.scheme() != "https" || url.port().is_some() {
        return false;
    }
    match url.host_str() {
        Some(
            "accounts.google.com"
            | "myaccount.google.com"
            | "consent.google.com"
            | "consent.youtube.com",
        ) => true,
        Some("www.youtube.com" | "youtube.com") => {
            matches!(url.path(), "/signin" | "/logout" | "/signout")
        }
        _ => false,
    }
}

pub(crate) fn open_browser(url: &str) -> Result<(), String> {
    let url = Url::parse(url).map_err(|error| error.to_string())?;
    if url.scheme() != "https" {
        return Err("Expected an HTTPS link.".into());
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("/usr/bin/open")
        .arg(url.as_str())
        .spawn()
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn set_status(app: &AppHandle, status: &str) {
    let state = app.state::<State>();
    *state.music.lock().unwrap() = MusicConnection {
        playback: Playback {
            status: status.into(),
            ..Playback::default()
        },
        loading_since: (status == "loading").then(Instant::now),
        ..MusicConnection::default()
    };
}

fn safe_web_navigation(url: &Url) -> bool {
    url.scheme() == "https" || url.as_str() == "about:blank"
}

fn start_account_flow(app: &AppHandle, target: Url) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(error) = open_account(&handle, target) {
            *handle.state::<State>().notice.lock().unwrap() = Some(error.to_string());
        }
    });
}

fn finish_account_flow(app: &AppHandle, target: Url) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window("library") {
            set_status(&handle, "loading");
            let _ = window.navigate(target);
            let _ = show(&window);
        }
        if let Some(account) = handle.get_webview_window("account") {
            let _ = account.destroy();
        }
    });
}

fn show(window: &WebviewWindow) -> tauri::Result<()> {
    window.show()?;
    window.unminimize()?;
    window.set_focus()
}

fn open_account(app: &AppHandle, url: Url) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("account") {
        window.navigate(url)?;
        return show(&window);
    }
    let popup = app.clone();
    let window = WebviewWindowBuilder::new(app, "account", WebviewUrl::External(url))
        .title("Google Account")
        .inner_size(790.0, 690.0)
        .min_inner_size(450.0, 540.0)
        .center()
        .on_navigation(safe_web_navigation)
        .on_page_load(move |window, page| {
            if page.event() == PageLoadEvent::Finished && is_music(page.url()) {
                finish_account_flow(window.app_handle(), page.url().clone());
            }
        })
        .on_new_window(move |url, _| {
            if safe_web_navigation(&url) && url.scheme() == "https" {
                start_account_flow(&popup, url);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    show(&window)
}

#[cfg(target_os = "macos")]
fn library_user_agent() -> String {
    // The library uses the system WebKit engine. Its default standalone UA omits the
    // Safari compatibility token YouTube Music checks. Google Account uses a separate
    // webview with WebKit's default identity and the same persistent website data store.
    let version = std::process::Command::new("/usr/libexec/PlistBuddy")
        .args([
            "-c",
            "Print CFBundleShortVersionString",
            "/Applications/Safari.app/Contents/Info.plist",
        ])
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|version| version.trim().to_owned())
        .filter(|version| {
            !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        })
        .unwrap_or_else(|| "17.0".into());
    format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{version} Safari/605.1.15 Sideband/{}",
        env!("CARGO_PKG_VERSION")
    )
}

pub(crate) fn open_library(app: &AppHandle) -> Result<(), String> {
    if let Some(account) = app.get_webview_window("account") {
        return show(&account).map_err(|error| error.to_string());
    }
    if let Some(window) = app.get_webview_window("library") {
        return show(&window).map_err(|error| error.to_string());
    }
    let result = (|| -> tauri::Result<()> {
        set_status(app, "loading");
        let nav = app.clone();
        let popup = app.clone();
        let builder = WebviewWindowBuilder::new(
            app,
            "library",
            WebviewUrl::External(Url::parse(HOME).unwrap()),
        )
        .title("YouTube Music — Sideband")
        .inner_size(1130.0, 760.0)
        .min_inner_size(650.0, 420.0)
        .visible(false)
        .on_page_load(|window, page| match page.event() {
            PageLoadEvent::Started => set_status(window.app_handle(), "loading"),
            PageLoadEvent::Finished if is_music(page.url()) => {
                // Wry can queue scripts evaluated before the first document commits
                // without retaining their evaluation callbacks.
                window.state::<State>().music.lock().unwrap().page_loaded = true;
            }
            PageLoadEvent::Finished => {}
        })
        .on_navigation(move |url| {
            if is_account(url) {
                start_account_flow(&nav, url.clone());
                false
            } else {
                safe_web_navigation(url)
            }
        })
        .on_new_window(move |url, _| {
            if is_music(&url) {
                let handle = popup.clone();
                let _ = popup.run_on_main_thread(move || {
                    if let Some(window) = handle.get_webview_window("library") {
                        let _ = window.navigate(url);
                    }
                });
            } else if is_account(&url) {
                start_account_flow(&popup, url);
            }
            NewWindowResponse::Deny
        });
        #[cfg(target_os = "macos")]
        let builder = builder.user_agent(&library_user_agent());
        let window = builder.build()?;
        windows::restore(app, &window, LogicalSize::new(650.0, 420.0))?;
        show(&window)
    })();
    result.map_err(|error| {
        set_status(app, "error");
        error.to_string()
    })
}

pub(crate) fn reload(app: &AppHandle) -> Result<(), String> {
    let Some(window) = app.get_webview_window("library") else {
        return open_library(app);
    };
    set_status(app, "loading");
    let result = if window.url().is_ok_and(|url| is_music(&url)) {
        window.reload()
    } else {
        window.navigate(Url::parse(HOME).unwrap())
    };
    result.map_err(|error| {
        set_status(app, "error");
        error.to_string()
    })
}

pub(crate) fn refresh(app: &AppHandle) {
    let Some(window) = app.get_webview_window("library") else {
        return;
    };
    let state = app.state::<State>();
    let poll = state.music.lock().unwrap().begin_poll(Instant::now());
    let Some(poll) = poll else { return };
    if !window.url().is_ok_and(|url| is_music(&url)) {
        state.music.lock().unwrap().finish_poll(poll, None);
        return;
    }
    let handle = app.clone();
    let script = format!("({BRIDGE})(null)");
    if window
        .eval_with_callback(script, move |result| {
            let state = handle.state::<State>();
            let playback = serde_json::from_str::<Playback>(&result).ok();
            state.music.lock().unwrap().finish_poll(poll, playback);
        })
        .is_err()
    {
        state.music.lock().unwrap().finish_poll(poll, None);
    }
}

pub(crate) fn command(app: &AppHandle, action: &str, value: Option<f64>) -> Result<(), String> {
    let Some(window) = app.get_webview_window("library") else {
        return Ok(());
    };
    let loaded = app.state::<State>().music.lock().unwrap().page_loaded;
    if !loaded || !window.url().is_ok_and(|url| is_music(&url)) {
        return Ok(());
    }
    let value = match action {
        "seek" => value.filter(|v| v.is_finite() && *v >= 0.0),
        "volume" => value
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, 100.0).round()),
        "select" => value.filter(|v| *v >= 0.0 && *v < 300.0 && v.fract() == 0.0),
        _ => None,
    };
    if matches!(action, "seek" | "volume" | "select") && value.is_none() {
        return Err("Invalid control value.".into());
    }
    let request = serde_json::json!({ "action": action, "value": value });
    window
        .eval(format!("({BRIDGE})({request})"))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_poll_waits_for_a_loaded_document() {
        let start = Instant::now();
        let mut connection = MusicConnection::default();
        assert_eq!(connection.begin_poll(start), None);

        connection.page_loaded = true;
        assert_eq!(connection.begin_poll(start), Some(start));
        assert_eq!(
            connection.begin_poll(start + Duration::from_millis(450)),
            None
        );
    }

    #[test]
    fn a_missing_callback_does_not_block_polls_or_overwrite_newer_state() {
        let start = Instant::now();
        let mut connection = MusicConnection {
            page_loaded: true,
            ..MusicConnection::default()
        };
        assert_eq!(connection.begin_poll(start), Some(start));

        let retry = start + POLL_TIMEOUT;
        assert_eq!(connection.begin_poll(retry), Some(retry));
        connection.finish_poll(
            start,
            Some(Playback {
                title: "Stale".into(),
                ..Playback::default()
            }),
        );
        assert!(connection.playback.title.is_empty());
        assert_eq!(connection.pending_poll, Some(retry));

        connection.finish_poll(
            retry,
            Some(Playback {
                title: "Current".into(),
                ..Playback::default()
            }),
        );
        assert_eq!(connection.playback.title, "Current");
        assert_eq!(connection.pending_poll, None);
    }
}
