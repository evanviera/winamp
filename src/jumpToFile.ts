import { button, dropDown, el, listView, openDialog, type Dialog } from "./win98";
import { enqueue, playResult, search, type SearchFilter, type SearchResult } from "./ytmApi";

/**
 * Winamp 2's "Jump to file" (J), widened to all of YouTube Music: type, and
 * the list fills with songs, albums, artists and playlists. Enter (or a
 * double-click) plays the selection; "Current playlist" searches the Winamp
 * playlist like the original dialog did.
 */

export interface PlaylistEntry {
  id: number;
  title: string;
  artist: string;
  length: string;
}

export interface JumpOptions {
  /** Entries of the Winamp playlist, for "Current playlist". */
  playlist: () => PlaylistEntry[];
  /** Play a Winamp playlist entry. */
  jumpTo: (id: number) => void;
}

type Show = SearchFilter | "playlist";

const SHOW: [Show, string][] = [
  ["all", "All of YouTube Music"],
  ["songs", "Songs"],
  ["albums", "Albums"],
  ["artists", "Artists"],
  ["playlists", "Playlists"],
  ["videos", "Videos"],
  ["playlist", "Current playlist"],
];

type Row = { result?: SearchResult; entry?: PlaylistEntry; title: string; artist: string; type: string; length: string };

/** Only single songs can join YouTube Music's queue. */
const canEnqueue = (r: Row | null) =>
  !!r?.result?.videoId && ["Song", "Video", "Episode"].includes(r.result.type ?? "");

let dialog: Dialog | null = null;
let lastQuery = "";
let lastShow: Show = "all";

export function openJumpToFile(options: JumpOptions) {
  if (dialog) {
    dialog.root.querySelector<HTMLInputElement>(".w98-input")?.select();
    return;
  }
  const d = openDialog("Jump to file", 520, 400);
  dialog = d;
  d.onClose = () => (dialog = null);

  const input = el("input", "w98-input") as HTMLInputElement;
  input.type = "text";
  input.spellcheck = false;
  input.autocomplete = "off";
  input.value = lastQuery;
  input.setAttribute("aria-label", "Search for");
  const searchRow = el("div", "w98-row");
  searchRow.append(el("span", "w98-label", "Search for:"), input);

  const status = el("div", "w98-status");
  const setStatus = (text: string) => (status.textContent = text);

  const list = listView<Row>(
    [
      { label: "Title", width: "42%", cell: (r) => r.title },
      { label: "Artist", width: "30%", cell: (r) => r.artist },
      { label: "Type", width: "14%", cell: (r) => r.type },
      { label: "Length", cell: (r) => r.length },
    ],
    (r) => activate(r),
    () => updateButtons(),
  );

  const show = dropDown(SHOW, lastShow, (_value, byMouse) => {
    run();
    // A mouse pick hands the keyboard back to the search box; arrow keys
    // keep stepping through the list.
    if (byMouse) {
      input.focus();
      input.select();
    }
  });
  show.root.setAttribute("aria-label", "Show");

  const playButton = button("&Play", () => {
    const r = list.selected();
    if (r) activate(r);
  }, true);
  const enqueueButton = button("&Enqueue", async () => {
    const r = list.selected();
    if (!r?.result?.videoId || !canEnqueue(r)) return;
    setStatus(`Adding "${r.title}"…`);
    try {
      const ok = await enqueue(r.result.videoId);
      setStatus(ok ? `Added "${r.title}" to the queue.` : "YouTube Music did not add it to the queue.");
    } catch (err) {
      setStatus((err as Error).message);
    }
  });
  enqueueButton.title = "Add to the queue (Shift+Enter)";
  playButton.title = "Play now (Enter)";
  const closeButton = button("Close", () => d.close());

  const bottom = el("div", "w98-row");
  const spacer = el("div");
  spacer.style.flex = "1";
  bottom.append(el("span", "w98-label", "Show:"), show.root, spacer, playButton, enqueueButton, closeButton);

  d.body.append(searchRow, list.root, status, bottom);

  function updateButtons() {
    const r = list.selected();
    playButton.disabled = !r;
    enqueueButton.disabled = !canEnqueue(r);
  }

  async function activate(r: Row) {
    if (r.entry) {
      options.jumpTo(r.entry.id);
      d.close();
      return;
    }
    if (!r.result) return;
    try {
      setStatus(`Starting "${r.title}"…`);
      await playResult(r.result);
      d.close();
    } catch (err) {
      setStatus((err as Error).message);
    }
  }

  // --- Searching -----------------------------------------------------------------

  let generation = 0;
  let timer = 0;

  function run() {
    const query = input.value.trim();
    const mode = show.value as Show;
    lastQuery = input.value;
    lastShow = mode;
    const mine = ++generation;

    if (mode === "playlist") {
      const words = query.toLowerCase().split(/\s+/).filter(Boolean);
      const rows = options
        .playlist()
        .filter((e) => {
          const hay = `${e.artist} ${e.title}`.toLowerCase();
          return words.every((w) => hay.includes(w));
        })
        .map((entry) => ({ entry, title: entry.title, artist: entry.artist, type: "", length: entry.length }));
      list.setRows(rows);
      setStatus(`${rows.length} of ${options.playlist().length} playlist entries`);
      updateButtons();
      return;
    }

    if (!query) {
      list.setRows([]);
      setStatus("Type to search YouTube Music.");
      updateButtons();
      return;
    }
    setStatus("Searching…");
    search(query, mode)
      .then((results) => {
        if (mine !== generation) return;
        list.setRows(
          results.map((result) => ({
            result,
            title: result.title,
            artist: result.artist,
            type: result.type ?? "",
            length: result.length,
          })),
        );
        setStatus(results.length ? `${results.length} found` : `Nothing found for "${query}".`);
        updateButtons();
      })
      .catch((err: Error) => {
        if (mine === generation) setStatus(err.message);
      });
  }

  input.addEventListener("input", () => {
    clearTimeout(timer);
    // The playlist filter is instant; catalog searches wait for a pause in typing.
    timer = window.setTimeout(run, show.value === "playlist" ? 0 : 350);
  });


  // Like the original: arrow keys and Enter in the text box drive the list.
  // Shift+Enter enqueues.
  d.root.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "Enter" && e.shiftKey) {
        e.preventDefault();
        e.stopPropagation();
        if (!enqueueButton.disabled) enqueueButton.click();
      }
    },
    true,
  );
  input.addEventListener("keydown", (e) => {
    if (["ArrowDown", "ArrowUp", "PageDown", "PageUp"].includes(e.key) || e.key === "Enter") {
      e.preventDefault();
      list.root.dispatchEvent(new KeyboardEvent("keydown", { key: e.key }));
    }
  });

  updateButtons();
  input.focus();
  input.select();
  run();
}
