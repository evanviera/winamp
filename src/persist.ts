/**
 * Remembers the Winamp layout and settings between launches (localStorage),
 * and the active skin (IndexedDB, since parsed skins can be a few MB).
 */

const LAYOUT_KEY = "ytamp.layout.v1";

type WindowId = "main" | "equalizer" | "playlist" | "milkdrop";
const WINDOW_IDS: WindowId[] = ["main", "equalizer", "playlist", "milkdrop"];

export interface SavedLayout {
  positions: Record<WindowId, { x: number; y: number }>;
  open: Record<WindowId, boolean>;
  shade: Record<WindowId, boolean>;
  playlistSize: [number, number];
  /** Missing in layouts saved before MilkDrop was added. */
  milkdropSize?: [number, number];
  doubled: boolean;
  /** Overlay zoom (2 = double size). Missing in layouts from Webamp's own doubling. */
  zoom?: number;
  volume: number;
  balance: number;
  eq: { on: boolean; sliders: Record<string, number> };
  timeMode: string;
  visualizerStyle: number;
  skinIndex: number | null;
  /** Stable id of the active listed skin (the index shifts when skins are added). */
  skinKey?: string | null;
}

export function loadLayout(): SavedLayout | null {
  try {
    const raw = localStorage.getItem(LAYOUT_KEY);
    return raw ? (JSON.parse(raw) as SavedLayout) : null;
  } catch {
    return null;
  }
}

export function snapshot(state: any, zoom: number, skinIndex: number | null, skinKey: string | null): SavedLayout {
  const gen = state.windows.genWindows;
  const pick = <T>(fn: (w: any) => T) =>
    Object.fromEntries(WINDOW_IDS.filter((id) => gen[id]).map((id) => [id, fn(gen[id])])) as Record<WindowId, T>;
  return {
    positions: pick((w) => ({ x: w.position.x, y: w.position.y })),
    open: pick((w) => !!w.open),
    shade: pick((w) => !!w.shade),
    playlistSize: gen.playlist.size,
    milkdropSize: gen.milkdrop?.size,
    doubled: zoom === 2,
    zoom,
    volume: state.media.volume,
    balance: state.media.balance,
    eq: { on: state.equalizer.on, sliders: { ...state.equalizer.sliders } },
    timeMode: state.media.timeMode,
    visualizerStyle: state.display.visualizerStyle,
    skinIndex,
    skinKey,
  };
}

export function saveLayout(layout: SavedLayout) {
  try {
    localStorage.setItem(LAYOUT_KEY, JSON.stringify(layout));
  } catch {}
}

/** Webamp `windowLayout` option built from a saved layout. */
export function toWindowLayout(saved: SavedLayout) {
  const entry = (id: WindowId) => ({
    position: { left: saved.positions[id].x, top: saved.positions[id].y },
    shadeMode: saved.shade[id],
    closed: !saved.open[id],
  });
  return {
    main: entry("main"),
    equalizer: entry("equalizer"),
    playlist: {
      ...entry("playlist"),
      size: { extraWidth: saved.playlistSize[0], extraHeight: saved.playlistSize[1] },
    },
    milkdrop: saved.positions.milkdrop
      ? {
          ...entry("milkdrop"),
          size: { extraWidth: saved.milkdropSize?.[0] ?? 7, extraHeight: saved.milkdropSize?.[1] ?? 12 },
        }
      : { position: { left: 275, top: 0 }, size: { extraWidth: 7, extraHeight: 12 }, closed: true },
  };
}

// --- Skin data ---------------------------------------------------------------

const DB_NAME = "ytamp";
const STORE = "kv";

function db(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(STORE);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function kv<T>(mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest): Promise<T | undefined> {
  try {
    const d = await db();
    return await new Promise<T | undefined>((resolve, reject) => {
      const req = fn(d.transaction(STORE, mode).objectStore(STORE));
      req.onsuccess = () => resolve(req.result as T);
      req.onerror = () => reject(req.error);
    });
  } catch {
    return undefined;
  }
}

/** The payload of Webamp's SET_SKIN_DATA action, or null for the base skin. */
export const loadSkinData = () => kv<unknown>("readonly", (s) => s.get("skin"));
export const saveSkinData = (data: unknown) => kv("readwrite", (s) => s.put(data, "skin"));
export const clearSkinData = () => kv("readwrite", (s) => s.delete("skin"));
