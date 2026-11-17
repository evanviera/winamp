import { invoke } from "@tauri-apps/api/core";

/**
 * Webamp normally plays audio itself. This replacement "media" object is
 * plugged in through Webamp's `__customMediaClass` option and forwards every
 * transport / volume / EQ call to YouTube Music instead. Playback state flows
 * back the other way in `sync.ts`.
 */

type Handler = (...args: unknown[]) => void;

const BANDS = [60, 170, 310, 600, 1000, 3000, 6000, 12000, 14000, 16000] as const;

/**
 * Stands in for an AnalyserNode. Webamp's visualizer only reads time-domain
 * data (it runs its own FFT for the spectrum), which the adapter streams from
 * the Web Audio graph inside YouTube Music.
 */
export class RemoteAnalyser {
  fftSize = 2048;
  smoothingTimeConstant = 0;
  minDecibels = -100;
  maxDecibels = -30;
  readonly context = null;
  private wave = new Uint8Array(1024).fill(128);
  private receivedAt = 0;

  get frequencyBinCount() {
    return this.fftSize / 2;
  }

  push(samples: Uint8Array) {
    this.wave.set(samples.subarray(0, this.wave.length));
    this.receivedAt = performance.now();
  }

  /**
   * When YouTube Music cannot share its audio (WebKit on macOS/Linux), the
   * visualizer is driven by a synthesized signal while a track is playing.
   */
  simulate = false;

  getByteTimeDomainData(out: Uint8Array) {
    if (performance.now() - this.receivedAt > 300) {
      if (this.simulate) this.synthesize(out);
      else out.fill(128); // paused, or no data: draw silence
      return;
    }
    const n = Math.min(out.length, this.wave.length);
    out.set(this.wave.subarray(0, n));
    if (out.length > n) out.fill(128, n);
  }

  // Band levels drift on random walks, with a kick-drum pulse on the beat.
  private levels = [0.6, 0.5, 0.45, 0.4, 0.35, 0.3, 0.25, 0.2, 0.15, 0.1];
  private readonly bins = [2, 4, 7, 12, 20, 34, 58, 98, 165, 280];
  private phases = this.bins.map(() => Math.random() * Math.PI * 2);
  private lastSynth = 0;

  private synthesize(out: Uint8Array) {
    const now = performance.now();
    const dt = Math.min(0.1, (now - (this.lastSynth || now)) / 1000);
    this.lastSynth = now;
    const beat = (now / 500) % 1; // 120 bpm
    const kick = Math.exp(-beat * 6);
    this.levels = this.levels.map((l, i) => {
      const target = 0.15 + Math.random() * (0.9 - i * 0.06);
      return Math.max(0.02, l + (target - l) * Math.min(1, dt * (4 + i)));
    });
    const n = out.length;
    for (let j = 0; j < n; j++) {
      let v = 0;
      for (let k = 0; k < this.bins.length; k++) {
        const amp = this.levels[k] * (k < 2 ? 0.5 + kick : 1);
        v += amp * Math.sin((2 * Math.PI * this.bins[k] * j) / 1024 + this.phases[k]);
      }
      v += (Math.random() - 0.5) * 0.15;
      out[j] = Math.max(0, Math.min(255, Math.round(128 + v * 22)));
    }
    this.phases = this.phases.map((p, k) => p + dt * (3 + k * 2.3));
  }

  getByteFrequencyData(out: Uint8Array) {
    out.fill(0);
  }

  getFloatTimeDomainData(out: Float32Array) {
    const tmp = new Uint8Array(out.length);
    this.getByteTimeDomainData(tmp);
    for (let i = 0; i < out.length; i++) out[i] = (tmp[i] - 128) / 128;
  }

  getFloatFrequencyData(out: Float32Array) {
    out.fill(-Infinity);
  }

  connect() {}
  disconnect() {}
}

export function sendCommand(command: string, value?: unknown) {
  invoke("ytm_command", { command, value: value ?? null }).catch(() => {});
}

export class YtmMedia {
  private handlers = new Map<string, Set<Handler>>();
  readonly analyser = new RemoteAnalyser();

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
    return this.analyser as unknown as AnalyserNode;
  }

  dispose() {
    this.handlers.clear();
  }
}
