import { invoke } from "@tauri-apps/api/core";
import { button, el, listView, openDialog, tabs, type Dialog } from "./win98";
import { getLibrary, playPlaylist, type Collection, type Library } from "./ytmApi";

/**
 * "Load Playlist": the user's YouTube Music library as a plain list.
 * Double-click (or Enter, or Play) replaces the Winamp playlist with it and
 * starts playing.
 */

let dialog: Dialog | null = null;
let cached: Library | null = null;

export function openLoadPlaylist() {
  if (dialog) {
    dialog.root.querySelector<HTMLElement>(".w98-listview")?.focus();
    return;
  }
  const d = openDialog("Load Playlist", 440, 360);
  dialog = d;
  d.onClose = () => (dialog = null);

  const status = el("div", "w98-status");
  const setStatus = (text: string) => (status.textContent = text);

  const play = (c: Collection) => {
    playPlaylist(c.playlistId);
    d.close();
  };
  const list = listView<Collection>(
    [
      { label: "Name", width: "58%", cell: (c) => c.title },
      { label: "Details", cell: (c) => c.info },
    ],
    play,
    () => updateButtons(),
  );

  const kinds = ["playlists", "albums"] as const;
  const tabControl = tabs(["Playlists", "Albums"], () => show());
  tabControl.panel.append(list.root, status);

  const playButton = button("&Play", () => {
    const c = list.selected();
    if (c) play(c);
  }, true);
  const bookmarkButton = button("Add &Bookmark", async () => {
    const c = list.selected();
    if (!c) return;
    const added = await invoke<boolean>("add_bookmark", { title: c.title, playlistId: c.playlistId }).catch(() => false);
    setStatus(added ? `Added "${c.title}" to Bookmarks.` : `"${c.title}" is already in Bookmarks.`);
  });
  const cancelButton = button("Cancel", () => d.close());
  const buttons = el("div", "w98-buttons");
  buttons.append(playButton, bookmarkButton, cancelButton);
  d.body.append(tabControl.root, buttons);

  function updateButtons() {
    const has = !!list.selected();
    playButton.disabled = !has;
    bookmarkButton.disabled = !has;
  }

  function show() {
    const kind = kinds[Math.max(0, tabControl.selected)];
    const rows = cached?.[kind] ?? [];
    list.setRows(rows);
    updateButtons();
    if (cached && !cached.signedIn) {
      setStatus("Not signed in. Choose Account → Sign In with Firefox…");
    } else if (cached) {
      const noun = kind === "playlists" ? "playlist" : "album";
      setStatus(rows.length ? `${rows.length} ${noun}${rows.length === 1 ? "" : "s"}` : `No saved ${noun}s.`);
    }
  }

  tabControl.select(0);
  list.focus();
  if (!cached) setStatus("Loading your library from YouTube Music…");

  // Show the cached library at once, then refresh it.
  getLibrary()
    .then((library) => {
      cached = library;
      if (dialog === d) show();
    })
    .catch((err: Error) => {
      if (dialog === d) setStatus(err.message);
    });
}
