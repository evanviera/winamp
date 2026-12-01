# Winamp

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

- **Overlay.** A borderless, transparent window covers one display's work area.
  Webamp draws its windows inside it, so you can drag and dock them anywhere,
  like the original. The Rust side polls the cursor and makes everything outside
  the Winamp windows click-through (`hit_test_loop` in `src-tauri/src/lib.rs`).
  Drag a Winamp window by its title bar onto another display and the overlay
  moves there with it (windows you aren't dragging come along to the same spot).
  Winamp reopens on the display you left it on.
- **Playlist = YouTube Music queue.** The playlist mirrors "Up next". Double-click
  an entry to jump to it. Next, Previous, Play, Pause, Stop, seeking, volume,
  Shuffle and Repeat all drive YouTube Music. Removing or reordering entries in
  the Winamp playlist is ignored, because the queue is the source of truth.
- **Load Playlist** (the playlist's LIST ▸ Load list button, or ⌘O) brings up
  the Media Library on YouTube Music's own **Library ▸ Playlists** page, with
  everything YouTube Music offers there: artwork, opening a playlist to pick a
  song, Shuffle, editing your playlists. Playback carries on while it opens.
- **Jump to file** (J, or ⌘J) brings up the Media Library with YouTube Music's
  search box focused, suggestions and all.
- **Bookmarks ▸ Bookmark Current Playlist** (⌘B) adds the playlist or album open
  in the library (otherwise the one playing) to the **Bookmarks** menu for
  one-click play, like Winamp 2's bookmarks.
- **Playback ▸ Autoplay Similar Songs After Playlist** (⇧⌘A) is YouTube Music's
  Autoplay switch ("Add similar content to the end of the queue"). Turn it off
  and a playlist ends when its last song does; the suggested songs also leave
  the Winamp playlist. Winamp keeps YouTube Music on your choice when a new
  playlist starts, and flipping the switch inside YouTube Music updates the menu.
- **Double size** (⌘D, Ctrl+D or the clutter bar's D) zooms the whole Winamp
  layer 2x, playlist and MilkDrop included, so every pixel stays hard-edged
  (Webamp's own mode stretched only the main and EQ windows, softly).
- **Hotkeys.** From the Playback menu, in any Winamp window (the library too):
  Next Track ⌘→, Previous Track ⌘←, Stop ⌘., Skip Ahead / Back 10 seconds
  ⌥⌘→ / ⌥⌘←, Volume Up / Down ⌘↑ / ⌘↓. Space plays and pauses. While a Winamp
  window has the keyboard, Winamp's own keys work too: X play, C pause, V stop,
  Z previous, B next, ← / → seek 5 seconds, ↑ / ↓ volume, S shuffle, R repeat,
  J jump to file.
- **Eject, Play with an empty playlist, and the playlist's ADD button** open
  the Media Library. Dropping a YouTube or YouTube Music link onto Winamp opens it there.
- **Bookmark lookups** use YouTube Music's own internal API, called by the
  adapter inside the signed-in page (`requests` in `ytm-bridge.js`). Playing a
  bookmark goes through YouTube Music's player, so its queue stays the source of
  truth.
- **Only `ytm_state`, `ytm_vis` and `ytm_result` are exposed to music.youtube.com**
  (`src-tauri/capabilities/ytm-bridge.json`). Commands go the other way through
  `eval` of a JSON payload.

## Signing in (through Firefox)

Google sign-in is sent to **Firefox**, where your passwords and passkeys live:

1. Click **Sign in** in the library (or **Account → Sign In with Firefox…**).
   Google's sign-in page opens in Firefox. If Firefox is already signed in to
   YouTube, nothing needs confirming.
2. Winamp watches Firefox's default profile. As soon as Firefox holds a YouTube
   session, Winamp copies the Google and YouTube cookies into the library and
   reloads it, now signed in.

Winamp only reads cookies for `google.com` and `youtube.com` (no container or
partitioned cookies), from a temporary copy of `cookies.sqlite`, and never logs
their values. It refreshes them from Firefox at each launch, since Google rotates
session cookies over time. **Account → Sign Out of YouTube Music** clears them
from Winamp only; Firefox stays signed in. Turn off **Account → Use Firefox for
Google Sign-In** to sign in inside the library window instead.

## Skins

Right-click any Winamp window and choose **Skins** (Webamp's own menu), or use
the **Skins** menu in the macOS menu bar. Bundled skins:

| Group | Skins |
| --- | --- |
| Originals | Aeomanic: very minimal and dark, with one periwinkle accent (generated by `scripts/make-aeomanic-skin.py`) |
| Winamp defaults | Winamp 2.91 base (built in), Winamp 2.x Early Classic, Winamp Classic (Amber), Winamp3 Default, Winamp 5 Modern, Winamp 5.5 Bento (Classic ports of the 3/5 defaults) |
| Classics | Nucleo N-Log v2G, Nucleo AlienMind, TopazAmp, Vizor, Mac OS X Aqua, KGP NeoClassic, Zelda Amp, Axon, ElectroMagnetic Amp, Neon Orange, Purple Glow, Plasma, GooAmp, Paper-Amp, Blue Jeans, CyberJeans |
| Hi-Fi | Pioneer Wood, Blue Hi-Fi, Expensive Hi-Fi, Aluminum Alloy |

Sources and authors are in [public/skins/CREDITS.md](public/skins/CREDITS.md).

**Skins → Pixel-Perfect Playlist Font** sets every skin's playlist in
AeomanicPixel, the pixel font made for Aeomanic, with font smoothing off so it
stays hard-edged. The skin's playlist colours are kept. (Aeomanic always uses it.)

To add more skins:
- Drop any classic `.wsz` (or `.zip`) skin onto a Winamp window, or
- Put the files in the Skins folder (**Skins → Open Skins Folder**), then choose
  **Skins → Rescan Skins Folder**.

Thousands of classic skins are on the [Winamp Skin Museum](https://skins.webamp.org).
Your last skin, window layout, volume and EQ are restored at launch.

Winamp 3/5 "Modern" (`.wal`) skins are a different XML/MAKI format that Webamp
does not render, so the Winamp 3, 5 and Bento looks are included as their
community Classic ports.

## MilkDrop

**Visualization → MilkDrop** (⇧⌘K) opens Webamp's MilkDrop window. It runs
[Butterchurn](https://github.com/jberg/butterchurn), a WebGL port of MilkDrop 2,
with the full butterchurn-presets collection (about 500 presets). Presets change
every 15 seconds. Press **L** in the window (or **Visualization → Preset List…**)
to pick one. **MilkDrop on Desktop** puts it behind the Winamp windows, covering
the screen; right-click it to switch back.

**Geiss Presets Only** keeps MilkDrop on the 93 presets written or co-written by
Ryan Geiss, who wrote both MilkDrop and the original Geiss plugin. The Geiss and
Geiss 2 plugins themselves can't run here: they are closed-source Windows DLLs
built for Winamp's plugin interface and DirectDraw.

MilkDrop and the main-window visualizer analyse the same audio as the equalizer.
The native engine streams it to the overlay, where an AudioWorklet feeds it into
a silent Web Audio graph (`src/audioFeed.ts`). With the native engine off, a
synthesized signal drives them while music plays.

## Equalizer and visualizer

On macOS (14.2 or later) the Winamp equalizer, preamp and balance really
shape the sound, and the visualizer shows the music that is playing:

- YouTube Music's audio comes from Winamp's own WebKit helper process. Winamp
  taps only that process with a Core Audio process tap, muted while tapped. It
  runs the audio through a 10-band equalizer (the same filter shapes as Winamp
  and Webamp) and plays it to your default output. Code: `src-tauri/src/audio/`.
- The first time, macOS asks to let Winamp record system audio. If you don't
  allow it, Winamp notices the tap is silent, restores normal playback, and says
  so in the library window. To allow it later, open System Settings → Privacy &
  Security → Screen & System Audio Recording, then turn on **Window → Real
  Equalizer and Visualizer**.
- The engine follows output-device changes (for example AirPods connecting) and
  YouTube helper restarts. Microphones on headsets are never opened.
- Turn off **Window → Real Equalizer and Visualizer** to go back to plain
  playback with a simulated visualizer (and simulated MilkDrop input).

On Windows (WebView2) the adapter uses a Web Audio graph inside the page
instead. That path is untested.


## Develop

Requirements: Rust, Node.js 20+, and on macOS the Xcode Command Line Tools.

```sh
npm install
npm run tauri dev
```

`WINAMP_START_URL=https://music.youtube.com/watch?v=… npm run tauri dev` opens the
library on a specific page (debug builds only). Overlay errors are printed to the
terminal in dev.

## Build

```sh
npm run tauri build
```

Output: `src-tauri/target/release/bundle/macos/Winamp.app` and a `.dmg` (ad-hoc signed).

## Notes

This is an unofficial fan project. It is not affiliated with Winamp, Nullsoft,
Llama Group, Google or YouTube. The adapter works by reading YouTube Music's page,
so changes to that site may need adapter updates (`src-tauri/src/ytm-bridge.js`).
