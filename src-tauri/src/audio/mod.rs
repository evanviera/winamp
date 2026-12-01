//! Real equalizer and visualizer for YouTube Music's audio.
//!
//! On macOS the audio of Winamp's WebKit helper is captured with a Core Audio
//! process tap, run through the Winamp equalizer and played to the default
//! output device (see `coreaudio.rs`). This module keeps that engine alive:
//! it starts it once the helper exists, rebuilds it when the helper or the
//! output device changes, and gives up (restoring normal playback) if the tap
//! stalls or stays silent while music should be playing, which is what
//! happens without the "System Audio Recording" permission.
//!
//! The visualizer thread streams the processed audio to the overlay.

pub mod dsp;
#[cfg(target_os = "macos")]
mod coreaudio;

use dsp::{Params, VisRing};
use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Turned off in the menu, or not supported on this system.
    Off,
    /// Waiting for YouTube Music to produce sound.
    Waiting,
    Active,
    /// Gave up; normal playback continues. The reason is shown to the user.
    Unavailable(String),
}

pub struct Audio {
    pub params: Arc<Params>,
    vis: Arc<VisRing>,
    enabled: AtomicBool,
    shutdown: AtomicBool,
    playing: AtomicBool,
    volume: AtomicU32,
    muted: AtomicBool,
    /// Sample rate of the running engine, for the visualizer stream.
    sample_rate: AtomicU32,
    status: Mutex<Status>,
    #[cfg(target_os = "macos")]
    stats: Arc<coreaudio::Stats>,
    #[cfg(target_os = "macos")]
    engine: Mutex<Option<coreaudio::Engine>>,
}

impl Audio {
    pub fn new(enabled: bool) -> Self {
        Self {
            params: Arc::new(Params::default()),
            vis: Arc::new(VisRing::default()),
            enabled: AtomicBool::new(enabled),
            shutdown: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            volume: AtomicU32::new(100),
            muted: AtomicBool::new(false),
            sample_rate: AtomicU32::new(48_000),
            status: Mutex::new(Status::Waiting),
            #[cfg(target_os = "macos")]
            stats: Arc::new(coreaudio::Stats::default()),
            #[cfg(target_os = "macos")]
            engine: Mutex::new(None),
        }
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
        *self.status.lock().unwrap() = if on { Status::Waiting } else { Status::Off };
    }

    /// Track what YouTube Music is doing (from the adapter's reports).
    pub fn note_ytm_state(&self, state: &Value) {
        if let Some(p) = state.get("playing").and_then(Value::as_bool) {
            self.playing.store(p, Ordering::Relaxed);
        }
        if let Some(v) = state.get("volume").and_then(Value::as_f64) {
            self.volume.store(v.round().max(0.0) as u32, Ordering::Relaxed);
        }
        if let Some(m) = state.get("muted").and_then(Value::as_bool) {
            self.muted.store(m, Ordering::Relaxed);
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        #[cfg(target_os = "macos")]
        {
            self.engine.lock().unwrap().take();
        }
    }

    /// Start the engine manager and the visualizer stream.
    pub fn start(self: &Arc<Self>, app: AppHandle) {
        #[cfg(target_os = "macos")]
        {
            let me = self.clone();
            let notify = app.clone();
            std::thread::Builder::new()
                .name("winamp-audio-manager".into())
                .spawn(move || me.manage(notify))
                .ok();
            let me = self.clone();
            std::thread::Builder::new()
                .name("winamp-visualizer".into())
                .spawn(move || me.stream_visualizer(app))
                .ok();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = app;
            *self.status.lock().unwrap() = Status::Off;
        }
    }

    #[cfg(target_os = "macos")]
    fn set_status(&self, app: &AppHandle, status: Status) {
        let mut current = self.status.lock().unwrap();
        if *current != status {
            eprintln!("[winamp audio] {status:?}");
            *current = status.clone();
            let label = match &status {
                Status::Active => "active".to_string(),
                Status::Waiting => "waiting".to_string(),
                Status::Off => "off".to_string(),
                Status::Unavailable(reason) => format!("unavailable: {reason}"),
            };
            let _ = app.emit_to("main", "audio-engine", label);
            if let (Status::Unavailable(reason), Some(library)) = (&status, app.get_webview_window("library")) {
                let payload = serde_json::json!({
                    "cmd": "banner",
                    "value": format!("Winamp equalizer is off: {reason}"),
                });
                let _ = library.eval(&format!(
                    "window.__ytampBridge && window.__ytampBridge.command({payload});"
                ));
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn manage(self: Arc<Self>, app: AppHandle) {
        use coreaudio::{clock_ms, default_output_device, helper_process_objects, tapping_supported, Engine};
        use std::time::Duration;

        if !tapping_supported() {
            self.set_status(&app, Status::Unavailable("needs macOS 14.2 or later".into()));
            return;
        }
        let mut failures = 0u32;
        let mut retry_at = 0u64;
        let mut started_at = 0u64;
        let mut callbacks_at_start = 0u64;
        let mut expect_sound_since: Option<u64> = None;

        while !self.shutdown.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            let now = clock_ms();
            let unavailable = matches!(*self.status.lock().unwrap(), Status::Unavailable(_));
            if !self.enabled.load(Ordering::Relaxed) || unavailable {
                self.engine.lock().unwrap().take();
                if !self.enabled.load(Ordering::Relaxed) {
                    self.set_status(&app, Status::Off);
                }
                failures = 0;
                continue;
            }
            if now < retry_at {
                continue;
            }

            let targets = helper_process_objects();
            let output = default_output_device();
            let mut engine = self.engine.lock().unwrap();
            if targets.is_empty() || output.is_none() {
                engine.take();
                self.set_status(&app, Status::Waiting);
                continue;
            }
            // A new engine gets no callbacks while macOS shows the audio
            // recording permission prompt, so give a silent start a minute.
            // An engine whose callbacks stop later (sleep, device unplugged)
            // is rebuilt after two seconds.
            let callbacks = self.stats.callbacks.load(Ordering::Relaxed);
            let ever_called = callbacks > callbacks_at_start;
            let grace = if ever_called { 2000 } else { 60_000 };
            let stalled = engine.is_some()
                && now.saturating_sub(started_at) > grace
                && now.saturating_sub(self.stats.last_callback_ms.load(Ordering::Relaxed)) > grace;
            let stale = engine
                .as_ref()
                .map(|e| e.targets != targets || Some(e.output) != output)
                .unwrap_or(true);
            if stale || stalled {
                engine.take();
                if stalled {
                    eprintln!("[winamp audio] callbacks stopped; rebuilding");
                }
                match Engine::start(
                    targets.clone(),
                    output.unwrap(),
                    self.params.clone(),
                    self.vis.clone(),
                    self.stats.clone(),
                ) {
                    Ok(e) => {
                        eprintln!(
                            "[winamp audio] tapping {} helper process(es) at {} Hz",
                            e.targets.len(),
                            e.sample_rate
                        );
                        self.sample_rate.store(e.sample_rate.round() as u32, Ordering::Relaxed);
                        started_at = now;
                        callbacks_at_start = self.stats.callbacks.load(Ordering::Relaxed);
                        self.stats.last_callback_ms.store(now, Ordering::Relaxed);
                        self.stats.last_sound_ms.store(now, Ordering::Relaxed);
                        expect_sound_since = None;
                        *engine = Some(e);
                        self.set_status(&app, Status::Active);
                    }
                    Err(err) => {
                        eprintln!("[winamp audio] could not start: {err}");
                        failures += 1;
                        retry_at = now + 10_000;
                        if failures >= 3 {
                            drop(engine);
                            self.set_status(&app, Status::Unavailable(err));
                        }
                        continue;
                    }
                }
            }

            // Silence watchdog. If YouTube Music is playing audibly but the tap
            // delivers nothing, the tap is not working (usually missing
            // permission) and the music is muted for nothing: give it back.
            let audible = self.playing.load(Ordering::Relaxed)
                && self.volume.load(Ordering::Relaxed) > 0
                && !self.muted.load(Ordering::Relaxed);
            let last_sound = self.stats.last_sound_ms.load(Ordering::Relaxed);
            if !audible {
                expect_sound_since = None;
            } else if callbacks <= callbacks_at_start {
                // Not running yet (permission prompt); nothing is muted.
                expect_sound_since = None;
            } else if now.saturating_sub(last_sound) < 1000 {
                expect_sound_since = None;
                failures = 0;
            } else {
                let since = *expect_sound_since.get_or_insert(now);
                if now.saturating_sub(since) > 4000 && now.saturating_sub(started_at) > 4000 {
                    engine.take();
                    failures += 1;
                    retry_at = now + 15_000;
                    expect_sound_since = None;
                    eprintln!("[winamp audio] tap is silent while playing; restoring normal output");
                    drop(engine);
                    if failures >= 3 {
                        self.set_status(
                            &app,
                            Status::Unavailable(
                                "macOS did not provide YouTube Music's audio. Allow Winamp under \
                                 System Settings → Privacy & Security → Screen & System Audio \
                                 Recording, then turn the equalizer back on in the Window menu."
                                    .into(),
                            ),
                        );
                    } else {
                        self.set_status(&app, Status::Waiting);
                    }
                }
            }
        }
        self.engine.lock().unwrap().take();
    }

    #[cfg(target_os = "macos")]
    fn stream_visualizer(self: Arc<Self>, app: AppHandle) {
        use coreaudio::clock_ms;
        // Every processed frame goes to the overlay, where it feeds a real Web
        // Audio graph that Winamp's visualizer and MilkDrop analyse. Payload:
        // "<sample rate>:<base64 of interleaved u8 L/R>".
        let mut cursor = 0usize;
        let mut bytes = Vec::with_capacity(8192);
        while !self.shutdown.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            bytes.clear();
            // Always advance, so a pause never replays stale audio.
            cursor = self.vis.read_since(cursor, 4096, &mut bytes);
            let fresh = clock_ms().saturating_sub(self.stats.last_callback_ms.load(Ordering::Relaxed)) < 300;
            let active = *self.status.lock().unwrap() == Status::Active;
            if bytes.is_empty() || !(active && fresh && self.playing.load(Ordering::Relaxed)) {
                continue;
            }
            let rate = self.sample_rate.load(Ordering::Relaxed);
            let _ = app.emit_to("main", "ytm-pcm", format!("{rate}:{}", base64(&bytes)));
        }
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_standard() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert_eq!(super::base64(&[128, 255, 0]), "gP8A");
    }
}
