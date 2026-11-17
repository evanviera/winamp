import { invoke } from "@tauri-apps/api/core";
import { AudioFeed } from "./audioFeed";

/**
 * Webamp normally plays audio itself. This replacement "media" object is
 * plugged in through Webamp's `__customMediaClass` option and forwards every
 * transport / volume / EQ call to YouTube Music instead. Playback state flows
 * back the other way in `sync.ts`.
 */

type Handler = (...args: unknown[]) => void;

const BANDS = [60, 170, 310, 600, 1000, 3000, 6000, 12000, 14000, 16000] as const;

export function sendCommand(command: string, value?: unknown) {
  invoke("ytm_command", { command, value: value ?? null }).catch(() => {});
}

export class YtmMedia {
  private handlers = new Map<string, Set<Handler>>();
  /** The audio YouTube Music is playing, for the visualizers (see audioFeed.ts). */
  readonly feed = new AudioFeed();

  /** Seconds, mirrored from YouTube Music. */
  elapsed = 0;
  length = 0;

  /** While > 0, calls coming from Webamp are state echoes and not forwarded. */
  suppress = 0;

  /** Called when Webamp asks to play a playlist entry (url = `ytm:<index>:<videoId>`). */
  onLoadRequest: ((url: string, autoPlay: boolean) => void) | null = null;

  eq = {
    on: true,
    preamp: 50,
    bands: Object.fromEntries(BANDS.map((b) => [b, 50])) as Record<number, number>,
  };
  volume = 75;
  balance = 0;
  lastVolumeSentAt = 0;

  private send(command: string, value?: unknown) {
    if (this.suppress > 0) return;
    sendCommand(command, value);
  }

  private eqTimer = 0;
  private sendEq() {
    if (this.suppress > 0) return;
    clearTimeout(this.eqTimer);
    this.eqTimer = window.setTimeout(() => {
      sendCommand("eq", this.eq); // Web Audio path (Chromium webviews)
      this.sendNativeEq();
    }, 15);
  }

  /** The native equalizer (Core Audio tap on macOS). */
  private sendNativeEq() {
    invoke("audio_params", {
      on: this.eq.on,
      preamp: this.eq.preamp,
      bands: BANDS.map((b) => this.eq.bands[b]),
      balance: this.balance,
    }).catch(() => {});
  }

  /** Re-send everything Winamp owns (after YouTube Music (re)loads). */
  pushSettings() {
    sendCommand("volume", this.volume);
    sendCommand("balance", this.balance);
    sendCommand("eq", this.eq);
    this.sendNativeEq();
    this.lastVolumeSentAt = performance.now();
  }

  on(event: string, callback: Handler) {
    if (!this.handlers.has(event)) this.handlers.set(event, new Set());
    this.handlers.get(event)!.add(callback);
  }

  trigger(event: string, ...args: unknown[]) {
    this.handlers.get(event)?.forEach((cb) => cb(...args));
  }

  timeElapsed() {
    return this.elapsed;
  }

  duration() {
    return this.length;
  }

  async play() {
    this.send("play");
  }

  pause() {
    this.send("pause");
  }

  stop() {
    this.send("stop");
    if (this.suppress === 0) {
      this.elapsed = 0;
      this.trigger("timeupdate");
    }
  }

  seekToPercentComplete(percent: number) {
    this.seekToTime((this.length * percent) / 100);
  }

  seekToTime(time: number) {
    if (!this.length) return;
    const t = Math.max(0, Math.min(this.length, time));
    this.send("seek", t);
    if (this.suppress === 0) {
      this.elapsed = t;
      this.trigger("timeupdate");
    }
  }

  setVolume(volume: number) {
    this.volume = volume;
    if (this.suppress === 0) this.lastVolumeSentAt = performance.now();
    this.send("volume", volume);
  }

  setBalance(balance: number) {
    this.balance = balance;
    this.send("balance", balance);
    if (this.suppress === 0) this.sendNativeEq();
  }

  setPreamp(value: number) {
    this.eq.preamp = value;
    this.sendEq();
  }

  setEqBand(band: number, value: number) {
    this.eq.bands[band] = value;
    this.sendEq();
  }

  disableEq() {
    this.eq.on = false;
    this.sendEq();
  }

  enableEq() {
    this.eq.on = true;
    this.sendEq();
  }

  async loadFromUrl(url: string, autoPlay: boolean) {
    if (this.suppress > 0) return;
    this.onLoadRequest?.(url, autoPlay);
  }

  getAnalyser() {
    return this.feed.analyser;
  }

  dispose() {
    this.handlers.clear();
  }
}
