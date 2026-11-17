import { listen } from "@tauri-apps/api/event";
import { sendCommand } from "./ytmMedia";

/**
 * Data requests answered by the adapter inside the (hidden) YouTube Music
 * window, which calls YouTube Music's own API with the signed-in session.
 * See `requests` in src-tauri/src/ytm-bridge.js.
 */

export interface Collection {
  title: string;
  /** Second line as YouTube Music shows it, e.g. "Playlist • 52 songs". */
  info: string;
  playlistId: string;
  browseId: string | null;
}

export interface Library {
  signedIn: boolean;
  playlists: Collection[];
  albums: Collection[];
}

type Pending = { resolve: (v: any) => void; reject: (e: Error) => void; timer: number };
const pending = new Map<string, Pending>();
let listening: Promise<unknown> | null = null;

function ensureListening() {
  listening ??= listen<{ id: string; ok: boolean; data: unknown }>("ytm-result", (e) => {
    const p = pending.get(e.payload.id);
    if (!p) return;
    pending.delete(e.payload.id);
    clearTimeout(p.timer);
    if (e.payload.ok) p.resolve(e.payload.data);
    else p.reject(new Error(String(e.payload.data)));
  });
  return listening;
}

export async function ytmRequest<T>(kind: string, args?: unknown, timeoutMs = 20_000): Promise<T> {
  await ensureListening();
  const id = Math.random().toString(36).slice(2);
  return new Promise<T>((resolve, reject) => {
    const timer = window.setTimeout(() => {
      pending.delete(id);
      reject(new Error("YouTube Music did not answer. Is the Media Library window loaded?"));
    }, timeoutMs);
    pending.set(id, { resolve, reject, timer });
    sendCommand("request", { id, kind, args });
  });
}

export const getLibrary = () => ytmRequest<Library>("library");

export function playPlaylist(playlistId: string) {
  sendCommand("playPlaylist", { playlistId });
}

export type SearchFilter = "all" | "songs" | "albums" | "artists" | "playlists" | "videos";

export interface SearchResult {
  title: string;
  /** Song, Video, Album, Single, EP, Artist, Playlist or Episode. */
  type: string | null;
  artist: string;
  detail: string;
  length: string;
  videoId: string | null;
  playlistId: string | null;
  browseId: string | null;
}

export const search = (query: string, filter: SearchFilter) =>
  ytmRequest<SearchResult[]>("search", { query, filter: filter === "all" ? null : filter });

/** Play a search result the way YouTube Music would. */
export async function playResult(r: SearchResult) {
  if (r.type === "Artist" && r.browseId && !r.playlistId) {
    const mix = await ytmRequest<{ playlistId: string; params: string | null }>("artistMix", { browseId: r.browseId });
    sendCommand("playPlaylist", mix);
  } else if (r.playlistId && r.type !== "Song" && r.type !== "Video" && r.type !== "Episode") {
    sendCommand("playPlaylist", { playlistId: r.playlistId });
  } else if (r.videoId) {
    sendCommand("playPlaylist", { videoId: r.videoId });
  } else if (r.playlistId) {
    sendCommand("playPlaylist", { playlistId: r.playlistId });
  }
}

/** Add a song to the end of the queue. Resolves to whether it worked. */
export const enqueue = (videoId: string) => ytmRequest<boolean>("enqueue", { videoId });
