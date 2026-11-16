# Sideband

Sideband is a compact Apple Silicon player for YouTube Music. The Tauri app uses macOS WebKit for the full YouTube Music experience and mirrors its playback controls into a resizable player and an optional queue window.

## Use

Open `dist/Sideband.app` on macOS 14 or later. Click **YouTube Music** to browse or search. Use its **Sign in** link to open Google's account page. Once a track starts, close the library window to return to the compact controls while playback continues.

Click **Queue** to see Up next. Drag the queue near either edge of the compact player to dock it, or use the Dock/Undock button. Sideband saves its window sizes and positions, queue layout, and appearance. The Google and YouTube session is stored by WebKit. The **Playback** menu and the Sideband Dock menu provide transport actions. macOS media routing uses YouTube Music's WebKit media session.

## Winamp skins

Open **Skins** in the compact player for previews of the 12 bundled skins. The macOS **Skins** menu also lists them under **Winamp Defaults** and **Community Classics**. Choose a skin to apply it immediately and remember it for next launch. The collection includes the original Winamp 2.91 base, a reconstruction of the earlier Winamp 2 base, and Classic ports of the Winamp 3, Winamp 5 Modern, and Bento defaults. [Skin credits and sources](frontend/skins/credits.md).

Choose **Skins → Import Winamp Skin…** and select a Winamp Classic `.wsz` or its ZIP equivalent. Sideband renders the original 275 × 116 face, common bitmap controls and fonts, and the playlist colors and header when present. Enlarge the window for a 2× integer scale. **Skins → Use Sideband Skin** restores the built-in player, which has amber, mint, and ice palettes.

Classic skin support covers the compact player art and available playback controls. Winamp Modern `.wal` themes, shaped OS windows, custom cursors, visualizers, and equalizer panels are outside this release. The Winamp library control opens the full YouTube Music view.

## Build

Use Xcode Command Line Tools, Rust and Cargo, and Node.js with npm on an Apple Silicon Mac:

```sh
npx --yes @tauri-apps/cli@2.12.4 build --bundles app -- --locked
```

The bundle is created at `src-tauri/target/release/bundle/macos/Sideband.app`. The local build is ad hoc signed.

The playback adapter lives in `src-tauri/src/youtube-music.js`. It reads the YouTube Music page and invokes controls on that page, so YouTube Music governs playback, ads, and account access. Changes to the site's player can require adapter updates. The Google Account window uses the system WebKit identity. The library window identifies itself as Safari-compatible WebKit and includes the Sideband app identifier.

Classic sheet layout reference: [Webamp's sprite map](https://github.com/captbaritone/webamp/blob/master/packages/webamp/js/skinSprites.ts).
