import type Webamp from "webamp";
import { YtmMedia, sendCommand } from "./ytmMedia";

/**
 * Mirrors YouTube Music into Webamp: the play queue becomes the playlist,
 * and status, position, volume, shuffle and repeat follow YouTube Music.
 * YouTube Music stays the source of truth for what plays next.
 */

export interface QueueItem {
  id: string;
  title: string;
  artist: string;
  duration: number | null;
}

export interface FullState {
  kind: "full";
  session: string;
  ready: boolean;
  hasMedia: boolean;
  videoId: string;
  title: string;
  artist: string;
  album: string;
  art: string;
  playing: boolean;
  buffering: boolean;
  ad: boolean;
  volume: number;
  shuffle: boolean;
  repeat: "off" | "all" | "one";
  duration: number;
  position: number;
  queue: QueueItem[];
  current: number;
  audioGraph: boolean;
  muted: boolean;
  /** YouTube Music's Autoplay setting as the adapter enforces it (null until set). */
  autoplayPref?: boolean | null;
}

export interface TimeState {
  kind: "time";
  position: number;
  duration: number;
  playing: boolean;
  buffering: boolean;
}

/** Marks actions we dispatch ourselves so the guard middleware lets them through. */
export const FROM_YTM = { fromYtm: true } as const;

const PLAYING = "PLAYING";

/** Actions that would make the playlist disagree with YouTube Music's queue. */
const PLAYLIST_EDITS = new Set([
  "REMOVE_TRACKS",
  "REMOVE_ALL_TRACKS",
  "DRAG_SELECTED",
  "REVERSE_LIST",
  "RANDOMIZE_LIST",
  "SET_TRACK_ORDER",
  "ADD_TRACK_FROM_URL",
]);

/**
 * Redux middleware for Webamp's store. Shuffle and repeat clicks are sent to
 * YouTube Music (their lit state comes back from it); playlist edits are
 * ignored because the playlist is a live view of the queue.
 */
export const guardMiddleware =
  (store: { getState(): any }) => (next: (a: any) => any) => (action: any) => {
    if (!action?.fromYtm) {
      if (action?.type === "TOGGLE_SHUFFLE") {
        sendCommand("shuffle");
        return;
      }
      if (action?.type === "TOGGLE_REPEAT") {
        sendCommand("repeat", store.getState().media.repeat ? "off" : "all");
        return;
      }
      if (PLAYLIST_EDITS.has(action?.type)) return;
    }
    return next(action);
  };

export class YtmSync {
  private ids: number[] = [];
  private queueKeys: string[] = [];
  private nextId = 1_000_000;
  private state: FullState | null = null;
  private loadedKey = "";
  private session = "";
  private buffering = false;
  /** Last volume YouTube Music reported, to spot changes made inside it. */
  private ytmVolume: number | null = null;
  /** Whether this YouTube Music page has had a player yet. */
  private mediaSeen = false;

  constructor(
    private webamp: Webamp,
    private media: YtmMedia,
  ) {
    media.onLoadRequest = (url) => this.handleLoadRequest(url);
  }

  private get store() {
    return (this.webamp as any).store as { getState(): any; dispatch(a: any): any };
  }

  private quietly(fn: () => void) {
    this.media.suppress++;
    try {
      fn();
    } finally {
      this.media.suppress--;
    }
  }

  get current() {
    return this.state;
  }

  /** Webamp wants playlist entry N: translate into the YouTube Music action. */
  private handleLoadRequest(url: string) {
    const m = /^ytm:(\d+):(.*)$/.exec(url);
    if (!m) return;
    const index = Number(m[1]);
    const id = m[2];
    const cur = this.state?.current ?? -1;
    if (index === cur) sendCommand("play");
    else if (cur >= 0 && index === cur + 1) sendCommand("next");
    else if (cur >= 0 && index === cur - 1) sendCommand("previous");
    else sendCommand("select", { index, id });
  }

  apply(s: FullState | TimeState) {
    if (s.kind === "time") {
      this.applyTime(s);
      return;
    }
    if (s.session !== this.session) {
      this.session = s.session;
      this.mediaSeen = false;
      this.media.pushSettings();
    }
    // The player only exists once something is loaded; (re)apply Winamp's
    // volume, balance and EQ to it.
    if (s.hasMedia && !this.mediaSeen) {
      this.mediaSeen = true;
      this.ytmVolume = null;
      this.media.pushSettings();
    }
    // Something is playing but the queue panel is not in the DOM yet.
    if (s.queue.length === 0 && s.hasMedia && s.title) {
      s = {
        ...s,
        queue: [{ id: s.videoId, title: s.title, artist: s.artist, duration: s.duration || null }],
        current: 0,
      };
    }
    this.state = s;
    this.quietly(() => {
      this.syncQueue(s);
      this.syncCurrent(s);
      this.syncFlags(s);
      this.syncStatus(s.playing, s.buffering);
      this.media.length = s.duration || 0;
      this.media.elapsed = s.position || 0;
      this.media.feed.simulate = s.playing && !s.audioGraph;
      this.media.trigger("timeupdate");
    });
  }

  private applyTime(s: TimeState) {
    if (this.state) {
      this.state.position = s.position;
      this.state.playing = s.playing;
      this.media.feed.simulate = s.playing && !this.state.audioGraph;
    }
    this.quietly(() => {
      if (s.duration && Math.abs(s.duration - this.media.length) > 0.5) {
        this.media.length = s.duration;
        this.media.trigger("fileLoaded");
      }
      this.syncStatus(s.playing, s.buffering);
      this.media.elapsed = s.position;
      this.media.trigger("timeupdate");
    });
  }

  private addTrack(item: QueueItem, index: number) {
    const id = this.nextId++;
    const url = `ytm:${index}:${item.id}`;
    const name = item.artist ? `${item.artist} - ${item.title}` : item.title;
    this.store.dispatch({
      type: "ADD_TRACK_FROM_URL",
      id,
      url,
      defaultName: name,
      duration: item.duration,
      atIndex: index,
      ...FROM_YTM,
    });
    this.store.dispatch({
      type: "SET_MEDIA_TAGS",
      id,
      title: item.title,
      artist: item.artist || undefined,
      album: undefined,
      albumArtUrl: null,
      sampleRate: 44100,
      bitrate: 128000,
      numberOfChannels: 2,
    });
    this.ids[index] = id;
  }

  private syncQueue(s: FullState) {
    const keys = s.queue.map((q) => `${q.id}\u0000${q.title}\u0000${q.artist}`);
    const old = this.queueKeys;
    if (keys.length === old.length && keys.every((k, i) => k === old[i])) return;

    const isAppend = old.length > 0 && keys.length > old.length && old.every((k, i) => k === keys[i]);
    if (!isAppend) {
      this.store.dispatch({ type: "REMOVE_ALL_TRACKS", ...FROM_YTM });
      this.ids = [];
      this.loadedKey = "";
    }
    for (let i = isAppend ? old.length : 0; i < s.queue.length; i++) {
      this.addTrack(s.queue[i], i);
    }
    this.queueKeys = keys;
  }

  private syncCurrent(s: FullState) {
    const id = this.ids[s.current];
    if (id == null) return;
    const st = this.store.getState();
    if (st.playlist.currentTrack !== id) {
      this.store.dispatch({ type: "PLAY_TRACK", id });
    }
    const key = `${id}:${Math.round(s.duration)}`;
    if (s.duration > 0 && key !== this.loadedKey) {
      this.loadedKey = key;
      this.media.length = s.duration;
      this.media.trigger("fileLoaded"); // sets length, kbps and khz in the main window
    }
  }

  private syncFlags(s: FullState) {
    const media = this.store.getState().media;
    if (s.shuffle !== media.shuffle) this.store.dispatch({ type: "TOGGLE_SHUFFLE", ...FROM_YTM });
    const repeat = s.repeat !== "off";
    if (repeat !== media.repeat) this.store.dispatch({ type: "TOGGLE_REPEAT", ...FROM_YTM });
    // Winamp owns the volume. Only adopt a change the user made inside
    // YouTube Music (not its initial value, nor the echo of ours).
    const previous = this.ytmVolume;
    this.ytmVolume = s.volume;
    const echo = performance.now() - this.media.lastVolumeSentAt < 2000;
    if (previous == null || echo) return;
    if (s.volume !== previous && s.volume !== media.volume) {
      this.store.dispatch({ type: "SET_VOLUME", volume: s.volume });
    }
  }

  private syncStatus(playing: boolean, buffering: boolean) {
    const status = this.store.getState().media.status;
    if (playing && status !== PLAYING) this.media.trigger("playing");
    // (A "stopped" Webamp stays stopped while YouTube Music sits paused at 0.)
    if (!playing && status === PLAYING) this.store.dispatch({ type: "PAUSE" });
    if (buffering !== this.buffering) {
      this.buffering = buffering;
      this.media.trigger(buffering ? "waiting" : "stopWaiting");
    }
  }
}
