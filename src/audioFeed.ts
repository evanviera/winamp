import workletUrl from "./feedWorklet.js?url";

/**
 * A real Web Audio graph inside the overlay, fed with the audio YouTube Music
 * is playing (streamed from the native engine, or snapshots from the in-page
 * adapter on Chromium). Webamp's visualizer and the MilkDrop window both read
 * `analyser`. Nothing is audible: the graph ends in a zero gain.
 *
 *   ytamp-feed worklet ─▶ analyser ─▶ gain 0 ─▶ destination
 */
export class AudioFeed {
  readonly context = new AudioContext({ latencyHint: "playback" });
  readonly analyser = this.context.createAnalyser();
  private port: MessagePort | null = null;
  private pending: { simulate?: boolean } = {};

  constructor() {
    this.analyser.fftSize = 2048;
    this.analyser.smoothingTimeConstant = 0;
    const mute = this.context.createGain();
    mute.gain.value = 0;
    this.analyser.connect(mute).connect(this.context.destination);
    this.context.audioWorklet
      .addModule(workletUrl)
      .then(() => {
        const node = new AudioWorkletNode(this.context, "ytamp-feed", {
          numberOfInputs: 0,
          outputChannelCount: [2],
        });
        node.connect(this.analyser);
        this.port = node.port;
        if (this.pending.simulate !== undefined) this.port.postMessage(this.pending);
      })
      .catch((err) => console.error("visualizer feed unavailable", err));
    // In case the webview wants a user gesture before audio can run.
    const resume = () => {
      if (this.context.state !== "running") this.context.resume().catch(() => {});
    };
    resume();
    window.addEventListener("pointerdown", resume, true);
    window.addEventListener("keydown", resume, true);
  }

  /** Drive the visualizers with a synthesized signal while no audio arrives. */
  set simulate(on: boolean) {
    this.pending.simulate = on;
    this.port?.postMessage({ simulate: on });
  }

  /** Native engine payload: "<rate>:<base64 interleaved u8 L/R>". */
  pushNative(payload: string) {
    const colon = payload.indexOf(":");
    const rate = Number(payload.slice(0, colon));
    const bytes = decode(payload.slice(colon + 1));
    const frames = bytes.length >> 1;
    const l = new Float32Array(frames);
    const r = new Float32Array(frames);
    for (let i = 0; i < frames; i++) {
      l[i] = (bytes[2 * i] - 128) / 128;
      r[i] = (bytes[2 * i + 1] - 128) / 128;
    }
    this.post(l, r, rate);
  }

  /** A mono snapshot from the in-page adapter (about 30 per second). */
  pushSnapshot(bytes: Uint8Array) {
    const l = new Float32Array(bytes.length);
    for (let i = 0; i < bytes.length; i++) l[i] = (bytes[i] - 128) / 128;
    this.post(l, l.slice(), bytes.length * 30);
  }

  private post(l: Float32Array, r: Float32Array, rate: number) {
    if (!this.port || !(rate > 0)) return;
    if (this.context.state !== "running") this.context.resume().catch(() => {});
    this.port.postMessage({ l, r, rate }, [l.buffer, r.buffer]);
  }
}

function decode(b64: string): Uint8Array {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}
