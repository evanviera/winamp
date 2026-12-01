import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { sendCommand } from "./ytmMedia";

/**
 * Data requests answered by the adapter inside the YouTube Music window,
 * which calls YouTube Music's own API with the signed-in session.
 * See `requests` in src-tauri/src/ytm-bridge.js.
 */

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

/**
 * Bring up the Media Library on YouTube Music's own Library ▸ Playlists page
 * ("playlists", Winamp's Load Playlist) or with its search box focused
 * ("search", Winamp's Jump to file). Playback carries on while it navigates.
 */
export async function openInLibrary(place: "playlists" | "search") {
  await invoke("toggle_library", { show: true }).catch(() => {});
  sendCommand("go", place);
}

/** Show a short notice at the top of the Media Library window. */
const notice = (text: string, ms = 4000) => sendCommand("banner", { text, ms });

/**
 * Bookmarks ▸ Bookmark Current Playlist: the playlist or album open in the
 * library, otherwise the one playing.
 */
export async function bookmarkCurrent() {
  try {
    const c = await ytmRequest<{ title: string; playlistId: string }>("currentCollection");
    const added = await invoke<boolean>("add_bookmark", { title: c.title, playlistId: c.playlistId });
    notice(added ? `Added “${c.title}” to Bookmarks.` : `“${c.title}” is already in Bookmarks.`);
  } catch (e) {
    await invoke("toggle_library", { show: true }).catch(() => {});
    notice((e as Error).message, 6000);
  }
}
