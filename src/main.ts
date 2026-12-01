import Webamp from "webamp";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { YtmMedia, sendCommand } from "./ytmMedia";
import { YtmSync, guardMiddleware, type FullState, type TimeState } from "./sync";
import { trackHitRegions } from "./overlay";
import { doubleSizeMiddleware, getZoom, initDoubleSize, toggleDoubleSize } from "./doubleSize";
import { loadSkinList, type SkinEntry } from "./skins";
import { MilkdropControl, butterchurnOptions } from "./milkdrop";
import { bookmarkCurrent, openInLibrary } from "./ytmApi";
import {
  clearSkinData,
  loadLayout,
  loadSkinData,
  saveLayout,
  saveSkinData,
  snapshot,
  toWindowLayout,
} from "./persist";

const showLibrary = () => invoke("toggle_library", { show: true }).catch(() => {});

// Webamp opens a hidden <input type=file> for "Play file", Eject and the
// playlist's Add buttons. Music comes from YouTube Music here, so open the
// library instead. Skin (.wsz/.zip) and EQ (.eqf) pickers still work.
const nativeClick = HTMLInputElement.prototype.click;
HTMLInputElement.prototype.click = function (this: HTMLInputElement) {
  if (this.type === "file" && !this.accept) {
    showLibrary();
    return;
  }
  return nativeClick.call(this);
};

const debugLog = (...parts: unknown[]) =>
  invoke("debug_log", {
    message: parts.map((p) => (typeof p === "string" ? p : JSON.stringify(p))).join(" "),
  }).catch(() => {});

if (import.meta.env.DEV) {
  window.addEventListener("error", (e) => debugLog("error:", e.message, e.filename, e.lineno));
  window.addEventListener("unhandledrejection", (e) => debugLog("rejection:", String(e.reason)));
  for (const level of ["error", "warn"] as const) {
    const original = console[level].bind(console);
    console[level] = (...args: unknown[]) => {
      original(...args);
      debugLog(`console.${level}:`, ...args.map((a) => (a instanceof Error ? `${a.message}\n${a.stack}` : a)));
    };
  }
}

async function boot() {
  const saved = loadLayout();
  // Double size is a 2x zoom of the whole overlay (doubleSize.ts). Layouts
  // saved under Webamp's own doubling kept positions in screen pixels; at 2x
  // zoom a CSS pixel is two screen pixels, so halve them.
  const initialZoom = saved ? saved.zoom ?? (saved.doubled ? 2 : 1) : window.screen.width >= 1800 ? 2 : 1;
  if (saved && saved.zoom == null && saved.doubled) {
    for (const p of Object.values(saved.positions)) {
      p.x = Math.round(p.x / 2);
      p.y = Math.round(p.y / 2);
    }
  }
  let skins: SkinEntry[] = await loadSkinList();
  let skinIndex: number | null = saved?.skinKey
    ? skins.findIndex((s) => s.key === saved.skinKey)
    : saved?.skinIndex ?? null;
  if (skinIndex === -1) skinIndex = null;

  // Remember which listed skin the user picks from Webamp's own Skins menu.
  const nativeFetch = window.fetch.bind(window);
  window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
    const i = skins.findIndex((s) => s.url === url || new URL(s.url, location.href).href === url);
    if (i >= 0) skinIndex = i;
    return nativeFetch(input, init);
  };

  const skinMiddleware = () => (next: (a: any) => any) => (action: any) => {
    if (action?.type === "SET_SKIN_DATA") saveSkinData(action.data);
    if (action?.type === "LOAD_DEFAULT_SKIN") {
      skinIndex = null;
      clearSkinData();
    }
    return next(action);
  };

  const milkdrop = new MilkdropControl();
  const visSettings = await invoke<{ geissOnly: boolean; pixelFont?: boolean }>("vis_settings").catch(() => ({
    geissOnly: false,
    pixelFont: false,
  }));
  milkdrop.geissOnly = visSettings.geissOnly;
  // Skins ▸ Pixel-Perfect Playlist Font: AeomanicPixel for every skin (style.css).
  const setPixelFont = (on: boolean) => document.documentElement.classList.toggle("pixel-font", on);
  setPixelFont(!!visSettings.pixelFont);

  const webamp = new Webamp({
    __customMediaClass: YtmMedia as any,
    __customMiddlewares: [
      guardMiddleware as any,
      doubleSizeMiddleware as any,
      skinMiddleware as any,
      milkdrop.middleware as any,
    ],
    __butterchurnOptions: butterchurnOptions(saved?.open?.milkdrop ?? false),
    availableSkins: skins.map(({ url, name }) => ({ url, name })),
    windowLayout: saved
      ? toWindowLayout(saved)
      : {
          main: { position: { top: 0, left: 0 } },
          equalizer: { position: { top: 116, left: 0 } },
          playlist: { position: { top: 232, left: 0 }, size: { extraHeight: 4, extraWidth: 0 } },
          milkdrop: { position: { top: 0, left: 275 }, size: { extraHeight: 12, extraWidth: 7 }, closed: true },
        },
    // Webamp always runs at 1x; double size is the overlay zoom.
    enableDoubleSizeMode: false,
    enableHotkeys: true,
    zIndex: 10,
    handleTrackDropEvent: (e) => {
      const files: File[] = Array.from(e.dataTransfer.files);
      // Let Webamp load dropped skins itself.
      if (files.some((f) => /\.(wsz|zip)$/i.test(f.name))) return null;
      const text = e.dataTransfer.getData("text/uri-list") || e.dataTransfer.getData("text/plain");
      const url = text.split(/\s+/).find((t: string) => /^https?:\/\/(.+\.)?(youtube\.com|youtu\.be)\//.test(t));
      if (url) sendCommand("navigate", url);
      return [];
    },
    handleAddUrlEvent: () => {
      showLibrary();
      return null;
    },
    handleLoadListEvent: () => {
      openInLibrary("playlists");
      return null;
    },
    handleSaveListEvent: () => null,
  });

  const store = (webamp as any).store;
  const media = (webamp as any).media as YtmMedia;
  const sync = new YtmSync(webamp, media);

  initDoubleSize(store, initialZoom);

  // Restore the last skin before first paint.
  const skinData = await loadSkinData();
  if (skinData) store.dispatch({ type: "SET_SKIN_DATA", data: skinData });

  // Restore settings. These go through Webamp, so they reach YouTube Music too.
  if (saved) {
    store.dispatch({ type: "SET_VOLUME", volume: saved.volume });
    store.dispatch({ type: "SET_BALANCE", balance: saved.balance });
    for (const [band, value] of Object.entries(saved.eq.sliders)) {
      store.dispatch({ type: "SET_BAND_VALUE", band: band === "preamp" ? band : Number(band), value });
    }
    store.dispatch({ type: saved.eq.on ? "SET_EQ_ON" : "SET_EQ_OFF" });
    if (saved.timeMode && saved.timeMode !== store.getState().media.timeMode) {
      store.dispatch({ type: "TOGGLE_TIME_MODE" });
    }
    for (let i = 0; i < 4 && store.getState().display.visualizerStyle !== saved.visualizerStyle; i++) {
      store.dispatch({ type: "TOGGLE_VISUALIZER_STYLE" });
    }
  }

  webamp.onWillClose((cancel) => {
    cancel();
    invoke("quit_app");
  });
  webamp.onMinimize(() => invoke("minimize_player"));

  await webamp.renderWhenReady(document.getElementById("app")!);

  // The cached skin paints instantly, but it is a parsed snapshot: if the
  // skin's file has changed since (an app update, or a new copy in the Skins
  // folder), load the file again so the change shows up.
  if (skinIndex != null && skins[skinIndex]) refreshSkinIfChanged(webamp, skins[skinIndex]);

  if (saved) {
    // Put windows back exactly where they were instead of re-centering.
    store.dispatch({ type: "UPDATE_WINDOW_POSITIONS", positions: saved.positions, absolute: true });
  } else {
    // First launch: classic stack in the top-left corner, library beside it.
    const h = 116;
    store.dispatch({
      type: "UPDATE_WINDOW_POSITIONS",
      positions: {
        main: { x: 40, y: 40 },
        equalizer: { x: 40, y: 40 + h },
        playlist: { x: 40, y: 40 + 2 * h },
        milkdrop: { x: 40 + 275, y: 40 },
      },
      absolute: true,
    });
    showLibrary();
  }

  trackHitRegions();

  // --- Hotkeys -------------------------------------------------------------------
  // Webamp brings Winamp's own keys while a Winamp window has the keyboard:
  // X play, C pause, V stop, Z previous, B next, ←/→ seek 5 s, ↑/↓ volume,
  // S shuffle, R repeat. The Playback menu adds Mac-style ones (⌘←/⌘→ …).
  const togglePlay = () => (webamp.getMediaStatus() === "PLAYING" ? webamp.pause() : webamp.play());
  const nudgeVolume = (delta: number) => {
    const volume = store.getState().media.volume as number;
    webamp.setVolume(Math.max(0, Math.min(100, volume + delta)));
  };
  // Space plays and pauses, as in most Mac players.
  document.addEventListener("keydown", (e) => {
    if (e.key !== " " || e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
    const t = e.target as HTMLElement;
    if (t.closest?.("input, textarea, select, button")) return;
    e.preventDefault();
    togglePlay();
  });

  // --- Jump to file (J) -------------------------------------------------------
  // J, as in Winamp, while a Winamp window has the keyboard: YouTube Music's
  // own search, in the Media Library.
  document.addEventListener("keydown", (e) => {
    if (e.key !== "j" && e.key !== "J") return;
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target as HTMLElement;
    if (t.closest?.("input, textarea, select")) return;
    e.preventDefault();
    openInLibrary("search");
  });

  // Persist layout/settings whenever they change.
  let saveTimer = 0;
  let lastSaved = "";
  store.subscribe(() => {
    clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => {
      const snap = snapshot(store.getState(), getZoom(), skinIndex, skinIndex != null ? skins[skinIndex]?.key ?? null : null);
      const json = JSON.stringify(snap);
      if (json !== lastSaved) {
        lastSaved = json;
        saveLayout(snap);
      }
    }, 400);
  });

  // --- YouTube Music → Webamp -------------------------------------------------
  await listen<FullState | TimeState>("ytm-state", (e) => sync.apply(e.payload));
  // Audio for the visualizers: the native engine's stream (macOS), or
  // snapshots from the in-page Web Audio graph (Chromium webviews).
  await listen<string>("ytm-pcm", (e) => media.feed.pushNative(e.payload));
  await listen<string>("ytm-vis", (e) => {
    const bin = atob(e.payload);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    media.feed.pushSnapshot(bytes);
  });
  sendCommand("refresh");

  // --- Native menu ------------------------------------------------------------
  const applySkin = (i: number) => {
    if (!skins.length) return;
    const n = ((i % skins.length) + skins.length) % skins.length;
    skinIndex = n;
    webamp.setSkinFromUrl(skins[n].url);
  };

  await listen<string>("menu", async (e) => {
    const id = e.payload;
    if (id.startsWith("pb:")) {
      const action = id.slice(3);
      if (action === "toggle") togglePlay();
      else if (action === "play") webamp.play();
      else if (action === "pause") webamp.pause();
      else if (action === "stop") webamp.stop();
      else if (action === "next") webamp.nextTrack();
      else if (action === "previous") webamp.previousTrack();
      else if (action === "forward") webamp.seekForward(10);
      else if (action === "back") webamp.seekBackward(10);
      else if (action === "volup") nudgeVolume(5);
      else if (action === "voldown") nudgeVolume(-5);
    } else if (id === "skin:base") {
      store.dispatch({ type: "LOAD_DEFAULT_SKIN" });
    } else if (id.startsWith("skin:bundled:") || id.startsWith("skin:user:")) {
      const key = id.slice("skin:".length);
      const i = skins.findIndex((s) => s.key === key);
      if (i >= 0) applySkin(i);
    } else if (id === "skin:next") {
      applySkin(skinIndex == null ? 0 : skinIndex + 1);
    } else if (id === "skin:previous") {
      applySkin(skinIndex == null ? skins.length - 1 : skinIndex - 1);
    } else if (id === "skin:reload") {
      const current = skinIndex != null ? skins[skinIndex]?.key : null;
      skins = await loadSkinList();
      skinIndex = current ? skins.findIndex((s) => s.key === current) : null;
      if (skinIndex === -1) skinIndex = null;
      store.dispatch({ type: "SET_AVAILABLE_SKINS", skins: skins.map(({ url, name }) => ({ url, name })) });
    } else if (id === "bm:add") {
      bookmarkCurrent();
    } else if (id === "vis:milkdrop") {
      store.dispatch({ type: "TOGGLE_WINDOW", windowId: "milkdrop" });
    } else if (id === "vis:desktop" || id === "vis:fullscreen") {
      const md = store.getState().milkdrop;
      if (!store.getState().windows.genWindows.milkdrop?.open) {
        store.dispatch({ type: "TOGGLE_WINDOW", windowId: "milkdrop" });
      }
      if (id === "vis:desktop") {
        store.dispatch({ type: "SET_MILKDROP_DESKTOP", enabled: md.display !== "DESKTOP" });
      } else {
        store.dispatch({ type: "SET_MILKDROP_FULLSCREEN", enabled: md.display !== "FULLSCREEN" });
      }
    } else if (id === "vis:next") {
      milkdrop.next();
    } else if (id === "vis:previous") {
      milkdrop.previous();
    } else if (id === "vis:random") {
      milkdrop.random();
    } else if (id === "vis:list") {
      if (!store.getState().windows.genWindows.milkdrop?.open) {
        store.dispatch({ type: "TOGGLE_WINDOW", windowId: "milkdrop" });
      }
      if (!store.getState().milkdrop.overlay) store.dispatch({ type: "TOGGLE_PRESET_OVERLAY" });
    } else if (id === "skin:pixelfont:on" || id === "skin:pixelfont:off") {
      setPixelFont(id === "skin:pixelfont:on");
    } else if (id === "vis:geiss:on" || id === "vis:geiss:off") {
      milkdrop.setGeissOnly(id === "vis:geiss:on");
    } else if (id === "win:double") {
      toggleDoubleSize();
    }
  });
}

boot().catch((e) => console.error("Winamp failed to start", e));

const SKIN_FILE_KEY = "ytamp.skinFile.v1";

/** Reload a listed skin from its file when the file differs from the cached one. */
async function refreshSkinIfChanged(webamp: Webamp, skin: SkinEntry) {
  try {
    const bytes = await (await fetch(skin.url)).arrayBuffer();
    const digest = await crypto.subtle.digest("SHA-256", bytes);
    const hash = Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
    const id = `${skin.key}:${hash}`;
    let previous: string | null = null;
    try {
      previous = localStorage.getItem(SKIN_FILE_KEY);
    } catch {}
    if (previous === id) return;
    webamp.setSkinFromUrl(skin.url);
    try {
      localStorage.setItem(SKIN_FILE_KEY, id);
    } catch {}
  } catch (e) {
    console.warn("Could not check the skin file", e);
  }
}
