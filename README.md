# YTAmp

A desktop Winamp 2 for YouTube Music, built with [Tauri 2](https://tauri.app).

The player is the real classic Winamp skin engine, as reimplemented by
[Webamp](https://github.com/captbaritone/webamp) (MIT). That means pixel-accurate
main, equalizer and playlist windows, window docking and snapping, shade mode,
double size, the marquee, the visualizer, and Winamp hotkeys. Behind it, YouTube
Music does the streaming. It runs in its own **Media Library** window, where you
sign in, search and pick music.

## How it works

```
┌────────────────────────── overlay window (transparent) ──────────────────────────┐
│  Webamp  ── custom media class (src/ytmMedia.ts) ──▶ ytm_command ──┐               │
│     ▲                                                              │               │
│     └── sync (src/sync.ts) ◀── ytm-state / ytm-vis events ◀──┐     │               │
└──────────────────────────────────────────────────────────────┼─────┼───────────────┘
                                                               │     ▼
┌──────────────── library window: music.youtube.com ───────────┴───────────────────┐
│  injected adapter (src-tauri/src/ytm-bridge.js): reads the player bar and queue, │
│  clicks YouTube Music's own controls, reports state back through Tauri IPC       │
└──────────────────────────────────────────────────────────────────────────────────┘
```

- **Overlay.** A borderless, transparent window covers the screen's work area.
  Webamp draws its windows inside it, so you can drag and dock them anywhere,
  like the original. The Rust side polls the cursor and makes everything outside
  the Winamp windows click-through (`hit_test_loop` in `src-tauri/src/lib.rs`).
- **Playlist = YouTube Music queue.** The playlist mirrors "Up next". Double-click
  an entry to jump to it. Next, Previous, Play, Pause, Stop, seeking, volume,
  Shuffle and Repeat all drive YouTube Music. Removing or reordering entries in
  the Winamp playlist is ignored, because the queue is the source of truth.
- **Eject, Play with an empty playlist, and the playlist's ADD/LIST buttons** open
  the Media Library. Dropping a YouTube or YouTube Music link onto Winamp opens it there.
- **Only `ytm_state` and `ytm_vis` are exposed to music.youtube.com**
  (`src-tauri/capabilities/ytm-bridge.json`). Commands go the other way through
  `eval` of a JSON payload.

## Skins

Right-click any Winamp window and choose **Skins** (Webamp's own menu), or use
the **Skins** menu in the macOS menu bar. Bundled skins:

| Group | Skins |
| --- | --- |
| Winamp defaults | Winamp 2.91 base (built in), Winamp 2.x Early Classic, Winamp3 Default, Winamp 5 Modern, Winamp 5.5 Bento (Classic ports of the 3/5 defaults) |
| Classics | Mac OS X Aqua, Zelda Amp, Nucleo AlienMind, Pioneer Wood, Blue Hi-Fi, Expensive Hi-Fi, KGP NeoClassic |

Sources and authors are in [public/skins/CREDITS.md](public/skins/CREDITS.md).

To add more skins:
- Drop any classic `.wsz` (or `.zip`) skin onto a Winamp window, or
- Put the files in the Skins folder (**Skins → Open Skins Folder**), then choose
  **Skins → Rescan Skins Folder**.

Thousands of classic skins are on the [Winamp Skin Museum](https://skins.webamp.org).
Your last skin, window layout, volume and EQ are restored at launch.

Winamp 3/5 "Modern" (`.wal`) skins are a different XML/MAKI format that Webamp
does not render, so the Winamp 3, 5 and Bento looks are included as their
community Classic ports.

## Platform notes

- **macOS.** WebKit cannot route YouTube Music's MediaSource audio through Web
  Audio (the stream goes silent), so the equalizer and balance do not change the
  sound. The visualizer animates from a synthesized signal while a track plays.
- **Windows (WebView2).** The adapter routes audio through a Web Audio graph, so the
  EQ, preamp and balance shape the sound and the visualizer shows the real waveform.
  This path has not been tested yet.
- The overlay covers the primary display only.

## Develop

Requirements: Rust, Node.js 20+, and on macOS the Xcode Command Line Tools.

```sh
npm install
npm run tauri dev
```

`YTAMP_START_URL=https://music.youtube.com/watch?v=… npm run tauri dev` opens the
library on a specific page (debug builds only). Overlay errors are printed to the
terminal in dev.

## Build

```sh
npm run tauri build
```

Output: `src-tauri/target/release/bundle/macos/YTAmp.app` and a `.dmg` (ad-hoc signed).

## Notes

YTAmp is an unofficial fan project. It is not affiliated with Winamp, Nullsoft,
Llama Group, Google or YouTube. The adapter works by reading YouTube Music's page,
so changes to that site may need adapter updates (`src-tauri/src/ytm-bridge.js`).
