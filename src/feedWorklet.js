// AudioWorklet that turns the audio streamed from the native engine into a
// continuous Web Audio signal, so a real AnalyserNode (Winamp's visualizer)
// and MilkDrop can analyse it. The output is never audible: it goes through a
// zero gain. When no audio arrives and `simulate` is set, it synthesizes a
// music-like signal instead.

const CAPACITY = 1 << 15; // frames (about 0.7 s at 48 kHz)
const TARGET_LATENCY = 0.06; // seconds of buffered source audio to aim for
const MAX_LATENCY = 0.25;

class FeedProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.l = new Float32Array(CAPACITY);
    this.r = new Float32Array(CAPACITY);
    this.written = 0; // total frames written
    this.pos = -1; // fractional read position in source frames; -1 = not started
    this.rate = sampleRate;
    this.lastData = -1;
    this.simulate = false;
    this.synth = new Synth();
    this.port.onmessage = (e) => {
      const m = e.data;
      if (m.l) this.write(m.l, m.r, m.rate);
      if (typeof m.simulate === "boolean") this.simulate = m.simulate;
    };
  }

  write(l, r, rate) {
    this.rate = rate;
    for (let i = 0; i < l.length; i++) {
      const k = (this.written + i) % CAPACITY;
      this.l[k] = l[i];
      this.r[k] = r[i];
    }
    this.written += l.length;
    this.lastData = currentTime;
  }

  process(_inputs, outputs) {
    const out = outputs[0];
    const L = out[0];
    const R = out[1] || out[0];
    const n = L.length;
    const step = this.rate / sampleRate;
    const buffered = this.written - this.pos;
    if (this.pos < 0 || buffered > this.rate * MAX_LATENCY || buffered < 0) {
      // Start, or catch up after a hiccup, a little behind the newest audio.
      this.pos = Math.max(0, this.written - this.rate * TARGET_LATENCY);
    }
    let i = 0;
    for (; i < n && this.pos + 1 < this.written; i++) {
      const idx = Math.floor(this.pos);
      const f = this.pos - idx;
      const a = idx % CAPACITY;
      const b = (idx + 1) % CAPACITY;
      L[i] = this.l[a] + (this.l[b] - this.l[a]) * f;
      R[i] = this.r[a] + (this.r[b] - this.r[a]) * f;
      this.pos += step;
    }
    if (i < n) {
      // Ran dry: silence, or the synthesized signal once audio has stopped.
      if (this.simulate && currentTime - this.lastData > 0.3) {
        this.synth.render(L, R, i, n);
      } else {
        L.fill(0, i);
        if (R !== L) R.fill(0, i);
      }
    }
    return true;
  }
}

// A few partials whose levels drift on random walks, with a 120 bpm kick.
class Synth {
  constructor() {
    this.freqs = [55, 110, 220, 440, 880, 1760, 3520, 7040, 11000];
    this.levels = this.freqs.map(() => 0.3);
    this.phases = this.freqs.map(() => Math.random() * Math.PI * 2);
    this.t = 0;
  }

  render(L, R, from, to) {
    const dt = 1 / sampleRate;
    this.levels = this.levels.map((v, k) => {
      const target = 0.05 + Math.random() * (0.6 - k * 0.05);
      return v + (target - v) * 0.05;
    });
    for (let i = from; i < to; i++) {
      const beat = (this.t * 2) % 1;
      const kick = Math.exp(-beat * 8);
      let v = 0;
      for (let k = 0; k < this.freqs.length; k++) {
        const amp = this.levels[k] * (k < 2 ? 0.4 + kick : 1);
        this.phases[k] += (2 * Math.PI * this.freqs[k]) * dt;
        v += amp * Math.sin(this.phases[k]);
      }
      v = v * 0.18 + (Math.random() - 0.5) * 0.03;
      L[i] = v;
      if (R !== L) R[i] = v;
      this.t += dt;
    }
    this.phases = this.phases.map((p) => p % (Math.PI * 2));
  }
}

registerProcessor("ytamp-feed", FeedProcessor);
