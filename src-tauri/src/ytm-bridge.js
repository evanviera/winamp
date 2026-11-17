// YTAmp adapter, injected into music.youtube.com (the "library" window).
//
// * Reports playback state, the play queue and the current position to the
//   Winamp overlay (`ytm_state`).
// * Runs transport commands sent by the overlay (`window.__ytampBridge.command`).
// * Answers data requests from the overlay (library playlists, ...) with
//   YouTube Music's own InnerTube API and the signed-in session (`ytm_result`).
// * Routes the page's <video> through a Web Audio graph so the Winamp
//   equalizer, preamp and balance really shape the sound, and streams the
//   waveform to the Winamp visualizer (`ytm_vis`).
//
// YouTube Music enforces Trusted Types, so this file never touches innerHTML.
(() => {
  if (window.top !== window || location.hostname !== "music.youtube.com") return;
  if (window.__ytampBridge) return;

  // Changes on every page load, so the overlay knows to re-send its settings.
  const session = Math.random().toString(36).slice(2);

  const invoke = (cmd, args) => {
    try {
      const p = window.__TAURI_INTERNALS__?.invoke(cmd, args);
      if (p && p.catch) p.catch(() => {});
    } catch {}
  };

  const $ = (sel, root = document) => (root ? root.querySelector(sel) : null);
  const $$ = (sel, root = document) => (root ? Array.from(root.querySelectorAll(sel)) : []);
  const text = (el) => (el?.textContent || "").replace(/\s+/g, " ").trim();
  const player = () => $("#movie_player");
  const video = () => $("ytmusic-player video") || $("video.html5-main-video") || $("video");
  const bar = () => $("ytmusic-player-bar");
  const usable = (el) => !!el && !el.disabled && el.getAttribute("aria-disabled") !== "true";

  const parseDuration = (s) => {
    if (!s) return null;
    const parts = s.trim().split(":").map(Number);
    if (parts.some((n) => !Number.isFinite(n))) return null;
    return parts.reduce((acc, n) => acc * 60 + n, 0);
  };

  // --- Queue -----------------------------------------------------------------

  function queueRows() {
    const queue = $("ytmusic-player-queue") || $("ytmusic-player-page #side-panel");
    // Song/video "counterpart" rows are hidden duplicates; skip them.
    return $$("ytmusic-player-queue-item", queue).filter((row) => !row.closest("#counterpart-renderer"));
  }

  function rowVideoId(row) {
    const data = row.data || row.__data?.data;
    return data?.videoId || data?.navigationEndpoint?.watchEndpoint?.videoId || "";
  }

  function rowInfo(row) {
    return {
      id: rowVideoId(row),
      title: text($(".song-title", row)),
      artist: text($(".byline", row)),
      duration: parseDuration(text($(".duration", row))),
    };
  }

  const isCurrentRow = (row) =>
    row.hasAttribute("selected") ||
    row.getAttribute("play-button-state") === "playing" ||
    row.getAttribute("play-button-state") === "paused";

  // --- State -------------------------------------------------------------------

  function repeatMode() {
    const btn = $(".repeat", bar());
    const label = (btn?.getAttribute("title") || btn?.getAttribute("aria-label") || "").toLowerCase();
    if (label.includes("one")) return "one";
    if (label.includes("all")) return "all";
    return "off";
  }

  function shuffleOn() {
    const btn = $(".shuffle", bar());
    if (!btn) return false;
    const pressed = btn.getAttribute("aria-pressed");
    if (pressed != null) return pressed === "true";
    return btn.hasAttribute("active") || btn.classList.contains("style-default-active");
  }

  function readState() {
    const p = player();
    const v = video();
    const rows = queueRows();
    const queue = rows.map(rowInfo);
    const current = rows.findIndex(isCurrentRow);
    const meta = navigator.mediaSession?.metadata;
    const byline = text($(".byline", bar())).split(" • ");
    const videoData = p?.getVideoData?.() || {};
    const ad = !!(p?.classList.contains("ad-showing") || p?.classList.contains("ad-interrupting"));
    const hasMedia = !!(videoData.video_id || (v && v.readyState > 0));
    const muted = p?.isMuted?.() ?? v?.muted ?? false;
    const volume = p?.getVolume?.() ?? (v ? Math.round(v.volume * 100) : 100);
    const title = meta?.title || text($(".title", bar())) || videoData.title || "";
    return {
      session,
      ready: !!$("ytmusic-app"),
      hasMedia,
      videoId: videoData.video_id || queue[current]?.id || "",
      title,
      artist: meta?.artist || byline[0] || videoData.author || "",
      album: meta?.album || byline[1] || "",
      art: meta?.artwork?.at(-1)?.src || "",
      playing: !!v && !v.paused && !v.ended,
      buffering: !!v && !v.paused && v.readyState < 3,
      ad,
      volume: muted ? 0 : Math.round(volume),
      shuffle: shuffleOn(),
      repeat: repeatMode(),
      duration: Number.isFinite(v?.duration) ? v.duration : p?.getDuration?.() || 0,
      position: v?.currentTime || 0,
      queue,
      current,
      audioGraph: graph.attached,
      muted,
    };
  }

  let lastSig = "";
  let lastFull = 0;
  function report(force = false) {
    const state = readState();
    const { position, buffering, ...rest } = state;
    const sig = JSON.stringify(rest);
    const now = Date.now();
    if (force || sig !== lastSig || now - lastFull > 5000) {
      lastSig = sig;
      lastFull = now;
      invoke("ytm_state", { state: { kind: "full", ...state } });
    } else {
      invoke("ytm_state", {
        state: { kind: "time", position, duration: state.duration, playing: state.playing, buffering },
      });
    }
  }

  // Throttled (not debounced): constant DOM churn must not starve reports.
  let reportTimer = 0;
  const scheduleReport = (delay = 120) => {
    if (reportTimer) return;
    reportTimer = setTimeout(() => {
      reportTimer = 0;
      report();
    }, delay);
  };

  // --- Audio graph (EQ / preamp / balance / visualizer) ------------------------

  const BANDS = [60, 170, 310, 600, 1000, 3000, 6000, 12000, 14000, 16000];
  const eqState = {
    on: true,
    preamp: 50,
    bands: Object.fromEntries(BANDS.map((b) => [b, 50])),
    balance: 0,
  };
  const graph = {
    attached: false,
    // WebKit's MediaElementAudioSourceNode returns silence for YouTube's
    // MediaSource streams (and would mute playback), so the graph is only used
    // in Chromium-based webviews (WebView2 on Windows).
    supported: !!window.chrome,
    enabled: !!window.chrome && localStorage.getItem("ytamp.audioGraph") !== "off",
    ctx: null,
    source: null,
    input: null,
    preamp: null,
    filters: [],
    panner: null,
    analyser: null,
    tap: null,
  };
  const toDb = (v) => (v / 100) * 24 - 12;

  function applyEq() {
    if (!graph.attached) return;
    graph.preamp.gain.value = Math.pow(10, toDb(eqState.preamp) / 20);
    graph.filters.forEach((f, i) => (f.gain.value = toDb(eqState.bands[BANDS[i]])));
    graph.panner.pan.value = eqState.balance / 100;
    graph.input.disconnect();
    graph.input.connect(eqState.on ? graph.preamp : graph.panner);
  }

  function attachGraph() {
    if (graph.attached || !graph.enabled) return;
    const v = video();
    // Only MediaSource streams are same-origin; other sources would go silent.
    if (!v || !(v.currentSrc || v.src || "").startsWith("blob:")) return;
    try {
      graph.ctx = graph.ctx || new AudioContext();
    } catch {
      return;
    }
    const ctx = graph.ctx;
    if (ctx.state !== "running") {
      ctx.resume().then(() => ctx.state === "running" && attachGraph()).catch(() => {});
      return;
    }
    try {
      graph.source = ctx.createMediaElementSource(v);
    } catch {
      return;
    }
    graph.input = ctx.createGain();
    graph.preamp = ctx.createGain();
    graph.panner = ctx.createStereoPanner();
    graph.analyser = ctx.createAnalyser();
    graph.analyser.fftSize = 2048;
    graph.analyser.smoothingTimeConstant = 0;
    let node = graph.preamp;
    graph.filters = BANDS.map((freq, i) => {
      const f = ctx.createBiquadFilter();
      f.type = i === 0 ? "lowshelf" : i === BANDS.length - 1 ? "highshelf" : "peaking";
      f.frequency.value = freq;
      node.connect(f);
      node = f;
      return f;
    });
    node.connect(graph.panner);
    graph.source.connect(graph.input);
    graph.panner.connect(ctx.destination);
    graph.panner.connect(graph.analyser);

    // ScriptProcessor callbacks keep firing while the window is hidden, unlike
    // timers, so they pace the visualizer stream.
    const buf = new Uint8Array(1024);
    let tick = 0;
    graph.tap = ctx.createScriptProcessor(1024, 1, 1);
    graph.tap.onaudioprocess = () => {
      if ((tick++ & 1) === 0) return; // ~21 frames per second
      const v2 = video();
      if (!v2 || v2.paused) return;
      graph.analyser.getByteTimeDomainData(buf);
      let s = "";
      for (let i = 0; i < buf.length; i++) s += String.fromCharCode(buf[i]);
      invoke("ytm_vis", { data: btoa(s) });
    };
    graph.analyser.connect(graph.tap);
    graph.tap.connect(ctx.destination);
    graph.attached = true;
    applyEq();
    report(true);
  }

  // --- Commands ------------------------------------------------------------------

  const click = (sel) => {
    const el = $(sel, bar());
    if (usable(el)) {
      el.click();
      return true;
    }
    return false;
  };

  function play() {
    const v = video();
    if (v && !v.paused) return;
    if (!click("#play-pause-button")) player()?.playVideo?.();
  }

  function pause() {
    const v = video();
    if (v && v.paused) return;
    if (!click("#play-pause-button")) player()?.pauseVideo?.();
  }

  function seek(seconds) {
    const p = player();
    if (p?.seekTo) p.seekTo(seconds, true);
    else if (video()) video().currentTime = seconds;
  }

  function selectRow({ index, id }) {
    const rows = queueRows();
    let row = rows[index];
    if (id && row && rowVideoId(row) && rowVideoId(row) !== id) {
      row = rows.find((r) => rowVideoId(r) === id) || row;
    }
    if (!row) return;
    const target =
      $("ytmusic-play-button-renderer", row) || $(".song-info", row) || $(".song-title", row) || row;
    target.click();
  }

  async function setRepeat(mode) {
    for (let i = 0; i < 3 && repeatMode() !== mode; i++) {
      if (!click(".repeat")) return;
      await new Promise((r) => setTimeout(r, 120));
    }
  }

  function navigate(url) {
    try {
      const u = new URL(url);
      if (u.hostname === "youtu.be") {
        u.search = `?v=${u.pathname.slice(1)}${u.search ? "&" + u.search.slice(1) : ""}`;
        u.pathname = "/watch";
      }
      if (!/(^|\.)youtube\.com$|^youtu\.be$/.test(u.hostname)) return;
      u.hostname = "music.youtube.com";
      location.assign(u.toString());
    } catch {}
  }

  // --- YouTube Music data (InnerTube, the API the page itself uses) -------------

  const cfg = (key) => {
    try {
      return window.ytcfg?.get?.(key);
    } catch {
      return undefined;
    }
  };

  const cookie = (name) => {
    for (const part of document.cookie.split("; ")) {
      const eq = part.indexOf("=");
      if (part.slice(0, eq) === name) return part.slice(eq + 1);
    }
    return null;
  };

  async function sha1Hex(s) {
    const digest = await crypto.subtle.digest("SHA-1", new TextEncoder().encode(s));
    return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
  }

  // Same authorization the page sends: hashes of the SAPISID cookies.
  async function authorization() {
    const ts = Math.floor(Date.now() / 1000);
    const parts = [];
    for (const [name, scheme] of [
      ["SAPISID", "SAPISIDHASH"],
      ["__Secure-1PAPISID", "SAPISID1PHASH"],
      ["__Secure-3PAPISID", "SAPISID3PHASH"],
    ]) {
      const value = cookie(name);
      if (value) parts.push(`${scheme} ${ts}_${await sha1Hex(`${ts} ${value} ${location.origin}`)}`);
    }
    return parts.join(" ");
  }

  async function innertube(endpoint, body) {
    const context = cfg("INNERTUBE_CONTEXT");
    if (!context) throw new Error("YouTube Music is still loading. Try again in a moment.");
    const headers = {
      "Content-Type": "application/json",
      "X-Origin": location.origin,
      "X-Goog-AuthUser": String(cfg("SESSION_INDEX") ?? 0),
      "X-Youtube-Client-Name": String(cfg("INNERTUBE_CONTEXT_CLIENT_NAME") ?? 67),
      "X-Youtube-Client-Version": String(cfg("INNERTUBE_CLIENT_VERSION") ?? context.client?.clientVersion ?? ""),
    };
    const visitor = cfg("VISITOR_DATA");
    if (visitor) headers["X-Goog-Visitor-Id"] = visitor;
    const auth = await authorization();
    if (auth) headers.Authorization = auth;
    const res = await fetch(`/youtubei/v1/${endpoint}?prettyPrint=false`, {
      method: "POST",
      credentials: "include",
      headers,
      body: JSON.stringify({ context, ...body }),
    });
    if (!res.ok) throw new Error(`YouTube Music answered ${res.status}.`);
    return res.json();
  }

  // Responses are deeply nested renderer trees whose exact paths change often,
  // so items are found by renderer name wherever they are.
  function findAll(node, key, out = []) {
    if (!node || typeof node !== "object") return out;
    if (Array.isArray(node)) {
      for (const n of node) findAll(n, key, out);
      return out;
    }
    for (const k in node) {
      if (k === key) out.push(node[k]);
      else findAll(node[k], key, out);
    }
    return out;
  }
  const findFirst = (node, key) => findAll(node, key)[0];
  const textOf = (t) => (t ? t.simpleText ?? (t.runs || []).map((r) => r.text).join("") : "");

  // A playable collection (playlist, album, mix) from a library grid or list item.
  function collection(r, title, info) {
    const browseId = r.navigationEndpoint?.browseEndpoint?.browseId || null;
    const play = findFirst(r, "watchPlaylistEndpoint") || findFirst(r, "watchEndpoint");
    const playlistId = play?.playlistId || (browseId && browseId.startsWith("VL") ? browseId.slice(2) : null);
    if (!playlistId || !title) return null;
    return { title, info, playlistId, browseId };
  }

  function collections(json) {
    const items = [];
    for (const r of findAll(json, "musicTwoRowItemRenderer")) {
      items.push(collection(r, textOf(r.title), textOf(r.subtitle)));
    }
    for (const r of findAll(json, "musicResponsiveListItemRenderer")) {
      const cols = (r.flexColumns || []).map((c) => textOf(c.musicResponsiveListItemFlexColumnRenderer?.text));
      items.push(collection(r, cols[0], cols.slice(1).filter(Boolean).join(" • ")));
    }
    return items.filter(Boolean);
  }

  const continuationOf = (json) =>
    findFirst(json, "nextContinuationData")?.continuation || findFirst(json, "continuationCommand")?.token || null;

  // A library shelf with all of its pages.
  async function browseAll(browseId, maxPages = 20) {
    let json = await innertube("browse", { browseId });
    const seen = new Set();
    const items = [];
    for (let page = 0; page < maxPages; page++) {
      let added = 0;
      for (const item of collections(json)) {
        if (seen.has(item.playlistId)) continue;
        seen.add(item.playlistId);
        items.push(item);
        added++;
      }
      const token = continuationOf(json);
      if (!token || !added) break;
      json = await innertube("browse", { continuation: token });
    }
    return items;
  }

  // --- Search -----------------------------------------------------------------

  // Result filters, as YouTube Music's search page encodes them.
  const SEARCH_FILTERS = {
    songs: "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
    videos: "EgWKAQIQAWoKEAkQBRAKEAMQBA%3D%3D",
    albums: "EgWKAQIYAWoKEAkQBRAKEAMQBA%3D%3D",
    artists: "EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D",
    playlists: "EgeKAQQoAEABagoQCRAFEAoQAxAE",
  };
  const SHELF_TYPES = {
    songs: "Song", videos: "Video", albums: "Album", artists: "Artist",
    "community playlists": "Playlist", "featured playlists": "Playlist", playlists: "Playlist",
    episodes: "Episode", podcasts: "Podcast", profiles: "Profile",
  };
  const ITEM_TYPES = ["Song", "Video", "Album", "Single", "EP", "Artist", "Playlist", "Episode", "Podcast", "Profile"];
  const DURATION = /^\d{1,2}:\d{2}(:\d{2})?$/;

  // "Song • Artist • Album • 3:45" (the type word only appears in mixed results).
  function describe(metaText, shelfType) {
    // Statistics ("2.4M plays", "1.2M monthly audience") are not artists.
    const STAT = /\b(plays?|views?|subscribers?|monthly audience|listeners?|songs?|tracks?)$/i;
    let parts = metaText.split(" • ").map((p) => p.trim()).filter((p) => p && !STAT.test(p));
    let type = shelfType || null;
    if (parts.length && ITEM_TYPES.includes(parts[0])) {
      type = shelfType === "Album" || !shelfType ? parts[0] : shelfType;
      parts = parts.slice(1);
    }
    const at = parts.findIndex((p) => DURATION.test(p));
    const length = at >= 0 ? parts.splice(at, 1)[0] : "";
    return { type, artist: parts[0] || "", detail: parts.slice(1).join(" • "), length };
  }

  function searchItem(r, shelfType) {
    const cols = (r.flexColumns || []).map((c) => textOf(c.musicResponsiveListItemFlexColumnRenderer?.text));
    const title = cols[0];
    if (!title) return null;
    // Column 2 is "Song • Artist • Album • 3:45"; later columns hold play counts.
    const meta = describe(cols.slice(1).find(Boolean) || "", shelfType);
    if (!meta.length) {
      const fixed = (r.fixedColumns || []).map((c) => textOf(c.musicResponsiveListItemFixedColumnRenderer?.text));
      meta.length = fixed.find((t) => DURATION.test(t)) || "";
    }
    const browseId = r.navigationEndpoint?.browseEndpoint?.browseId || null;
    const videoId = r.playlistItemData?.videoId || findFirst(r.overlay, "watchEndpoint")?.videoId || null;
    const playlistId =
      findFirst(r, "watchPlaylistEndpoint")?.playlistId ||
      (browseId && browseId.startsWith("VL") ? browseId.slice(2) : null);
    if (!meta.type) meta.type = typeFromIds(videoId, browseId, playlistId);
    return { title, ...meta, videoId, playlistId, browseId };
  }

  // When a result does not say what it is, its ids do.
  function typeFromIds(videoId, browseId, playlistId) {
    if (videoId) return "Song";
    if (browseId?.startsWith("UC")) return "Artist";
    if (browseId?.startsWith("MPRE")) return "Album";
    if (playlistId || browseId?.startsWith("VL")) return "Playlist";
    return null;
  }

  // The "Top result" card at the start of a mixed search.
  function topResult(card) {
    const title = textOf(card.title);
    const run = card.title?.runs?.[0]?.navigationEndpoint || {};
    const meta = describe(textOf(card.subtitle), null);
    const browseId = run.browseEndpoint?.browseId || null;
    const videoId = run.watchEndpoint?.videoId || null;
    const playlistId =
      run.watchPlaylistEndpoint?.playlistId ||
      findFirst(card.thumbnailOverlay, "watchPlaylistEndpoint")?.playlistId ||
      (browseId && browseId.startsWith("VL") ? browseId.slice(2) : null);
    if (!title || !(videoId || playlistId || browseId)) return null;
    if (!meta.type) meta.type = typeFromIds(videoId, browseId, playlistId);
    return { title, ...meta, videoId, playlistId, browseId };
  }

  const playable = (item) =>
    item && item.type !== "Profile" && item.type !== "Podcast" &&
    (item.videoId || item.playlistId || (item.type === "Artist" && item.browseId));

  async function search({ query, filter }) {
    query = String(query || "").trim();
    if (!query) return [];
    const params = SEARCH_FILTERS[filter];
    const json = await innertube("search", params ? { query, params } : { query });
    // Sections of the first tab, in page order: the top-result card (with a
    // few songs), titled shelves, and one-item sections after "More results".
    const sections = findFirst(json, "sectionListRenderer")?.contents || [];
    const fallbackType = params ? SHELF_TYPES[filter] : null;
    const items = [];
    for (const section of sections) {
      if (section.musicCardShelfRenderer) {
        const card = section.musicCardShelfRenderer;
        items.push(topResult(card));
        for (const r of findAll(card.contents, "musicResponsiveListItemRenderer")) items.push(searchItem(r, null));
      } else if (section.musicShelfRenderer) {
        const shelf = section.musicShelfRenderer;
        const shelfType = SHELF_TYPES[textOf(shelf.title).toLowerCase()] || fallbackType;
        for (const r of findAll(shelf.contents, "musicResponsiveListItemRenderer")) items.push(searchItem(r, shelfType));
      } else {
        for (const r of findAll(section, "musicResponsiveListItemRenderer")) items.push(searchItem(r, fallbackType));
      }
    }
    const seen = new Set();
    return items.filter(playable).filter((i) => {
      const key = i.videoId || i.playlistId || i.browseId;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
  }

  // An artist plays as their radio (or shuffle) mix from the artist page.
  async function artistMix({ browseId }) {
    const json = await innertube("browse", { browseId });
    const mixes = findAll(json, "watchPlaylistEndpoint").filter((e) => e.playlistId);
    const radio = mixes.find((e) => /^RD/.test(e.playlistId)) || mixes[0];
    if (!radio) throw new Error("No radio for this artist.");
    return { playlistId: radio.playlistId, params: radio.params || null };
  }

  const requests = {
    async library() {
      if (!cfg("LOGGED_IN")) return { signedIn: false, playlists: [], albums: [] };
      const [playlists, albums] = await Promise.all([
        browseAll("FEmusic_liked_playlists"),
        browseAll("FEmusic_liked_albums").catch(() => []),
      ]);
      return { signedIn: true, playlists, albums };
    },
    search,
    artistMix,
    enqueue,
  };

  async function request({ id, kind, args }) {
    try {
      const fn = requests[kind];
      if (!fn) throw new Error(`Unknown request: ${kind}`);
      invoke("ytm_result", { id, ok: true, data: await fn(args || {}) });
    } catch (e) {
      invoke("ytm_result", { id, ok: false, data: String(e?.message || e) });
    }
  }

  // Start a song, playlist, album or mix in YouTube Music's own player, so its
  // queue (mirrored into the Winamp playlist) stays the source of truth.
  function playPlaylist({ playlistId, videoId, params }) {
    if (!playlistId && !videoId) return;
    const endpoint = {
      watchEndpoint: {
        ...(videoId ? { videoId } : {}),
        ...(playlistId ? { playlistId } : {}),
        ...(params ? { params } : {}),
      },
    };
    const params0 = new URL(location.href).searchParams;
    const before = `${params0.get("v")}|${params0.get("list")}`;
    const started = () => {
      const p = new URL(location.href).searchParams;
      if (playlistId) return p.get("list") === playlistId;
      return p.get("v") === videoId || `${p.get("v")}|${p.get("list")}` !== before;
    };
    try {
      $("ytmusic-app")?.dispatchEvent(
        new CustomEvent("yt-navigate", { bubbles: true, composed: true, detail: { endpoint } }),
      );
    } catch {}
    // If the in-app navigation did not take, load the watch page directly.
    setTimeout(() => {
      if (!started()) {
        const u = new URL("/watch", location.origin);
        if (videoId) u.searchParams.set("v", videoId);
        if (playlistId) u.searchParams.set("list", playlistId);
        location.assign(u.toString());
      }
    }, 2500);
  }

  // Add a song to the end of YouTube Music's queue, as its "Add to queue"
  // menu item does: fetch the queue entry, then add it to the queue's store.
  // Resolves to whether the queue actually grew.
  async function enqueue({ videoId }) {
    const queue = $("ytmusic-player-queue") || $("#queue");
    const store = queue?.queue?.store?.store || queue?.queue?.store || queue?.store?.store || queue?.store;
    const dispatch = (action) => (queue?.dispatch ? queue.dispatch(action) : store?.dispatch?.(action));
    const state = () => store?.getState?.()?.queue || {};
    if (!store?.getState) throw new Error("The YouTube Music queue is not available yet. Start playing something first.");
    const before = queueRows().length;
    const json = await innertube("music/get_queue", {
      videoIds: [videoId],
      queueContextParams: state().queueContextParams,
      queueInsertPosition: "INSERT_AT_END",
    });
    const items = (json.queueDatas || []).map((d) => d?.content).filter(Boolean);
    if (!items.length) throw new Error("YouTube Music returned nothing to add.");
    dispatch({
      type: "ADD_ITEMS",
      payload: {
        nextQueueItemId: state().nextQueueItemId,
        index: (state().items || []).length,
        items,
        shuffleEnabled: false,
        shouldAssignIds: true,
      },
    });
    for (let i = 0; i < 20; i++) {
      await new Promise((r) => setTimeout(r, 100));
      if (queueRows().length > before) return true;
    }
    return false;
  }

  const commands = {
    play,
    pause,
    stop() {
      pause();
      seek(0);
    },
    next() {
      if (!click(".next-button")) player()?.nextVideo?.();
    },
    previous() {
      // Winamp's Previous always changes track; YouTube Music restarts the
      // current one after a few seconds, so rewind first.
      const v = video();
      if (v) v.currentTime = 0;
      if (!click(".previous-button")) player()?.previousVideo?.();
    },
    seek,
    volume(value) {
      const p = player();
      if (!p?.setVolume) {
        if (video()) video().volume = value / 100;
        return;
      }
      if (value > 0 && p.isMuted?.()) p.unMute?.();
      p.setVolume(value);
      // Keep YouTube Music's own slider in sync.
      const slider = $("#volume-slider", bar());
      if (slider && "value" in slider) slider.value = value;
    },
    select: selectRow,
    shuffle() {
      click(".shuffle");
    },
    repeat(mode) {
      setRepeat(mode === "on" ? "all" : mode);
    },
    eq(value) {
      Object.assign(eqState, value || {});
      if (value?.bands) eqState.bands = { ...eqState.bands, ...value.bands };
      applyEq();
    },
    balance(value) {
      eqState.balance = value;
      applyEq();
    },
    audioGraph(on) {
      if (!graph.supported) return;
      localStorage.setItem("ytamp.audioGraph", on ? "on" : "off");
      if (!on && graph.attached) location.reload();
      graph.enabled = !!on;
      attachGraph();
    },
    navigate,
    request,
    playPlaylist,
    banner(text) {
      document.getElementById("ytamp-banner")?.remove();
      if (!text) return;
      const el = document.createElement("div");
      el.id = "ytamp-banner";
      el.textContent = text;
      Object.assign(el.style, {
        position: "fixed", top: "0", left: "0", right: "0", zIndex: "2147483647",
        padding: "10px 40px 10px 16px", background: "#1d1d2b", color: "#00e000",
        font: "13px/1.4 -apple-system, system-ui, sans-serif", borderBottom: "2px solid #4a4a6a",
      });
      const close = document.createElement("button");
      close.textContent = "×";
      Object.assign(close.style, {
        position: "absolute", right: "10px", top: "6px", background: "none", border: "0",
        color: "#ccc", font: "20px/1 sans-serif", cursor: "pointer",
      });
      close.onclick = () => el.remove();
      el.appendChild(close);
      (document.body || document.documentElement).appendChild(el);
    },
    refresh() {
      report(true);
    },
  };

  window.__ytampBridge = {
    command({ cmd, value }) {
      const fn = commands[cmd];
      if (!fn) return;
      try {
        fn(value);
      } catch (e) {
        console.warn("[ytamp]", cmd, e);
      }
      // A user gesture in the overlay is a good moment to start the graph.
      attachGraph();
      scheduleReport(250);
    },
  };

  // --- Observers -----------------------------------------------------------------

  // Media events do not bubble, but capture listeners on the document see them.
  for (const type of ["play", "pause", "playing", "waiting", "ended", "loadedmetadata", "durationchange", "volumechange", "emptied"]) {
    document.addEventListener(type, () => {
      attachGraph();
      scheduleReport(60);
    }, true);
  }
  document.addEventListener("timeupdate", () => report(), true);
  // Any interaction inside YouTube Music also unlocks the AudioContext.
  for (const type of ["pointerdown", "keydown"]) {
    document.addEventListener(type, () => setTimeout(attachGraph, 50), true);
  }

  const observer = new MutationObserver(() => scheduleReport(250));
  let watched = [];
  const watch = () => {
    const targets = [bar(), $("ytmusic-player-queue"), $("#movie_player")];
    if (targets.every((t, i) => t === watched[i])) return targets.every(Boolean);
    watched = targets;
    observer.disconnect();
    const [b, q, p] = targets;
    const deep = { subtree: true, childList: true, attributes: true, characterData: true };
    if (b) observer.observe(b, deep);
    if (q) observer.observe(q, deep);
    if (p) observer.observe(p, { attributes: true, attributeFilter: ["class"] });
    return targets.every(Boolean);
  };
  const boot = () => {
    if (!watch()) setTimeout(boot, 1000);
    report(true);
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", boot);
  else boot();
  // Slow heartbeat for anything the observers miss (and to re-watch new nodes).
  setInterval(() => {
    watch();
    report();
  }, 2000);
})();
