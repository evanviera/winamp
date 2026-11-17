/**
 * MilkDrop for Webamp: Butterchurn (a WebGL/WASM port of MilkDrop 2, MIT) and
 * the full butterchurn-presets collection, about 500 presets. Each preset is
 * a separate JSON file that loads only when it is shown.
 *
 * "Geiss Presets Only" keeps automatic cycling (and next/previous/random) on
 * presets written or co-written by Ryan Geiss, the author of the Geiss plugin
 * and of MilkDrop. Picking a preset by hand from the preset list still works.
 */

import presetIndex from "virtual:milkdrop-presets";

const sortKey = (name: string) => name.replace(/^[^a-z0-9]+/i, "").toLowerCase();

export const presets = presetIndex
  .map(({ name, url }) => ({ name, butterchurnPresetUrl: url }))
  .sort((a, b) => sortKey(a.name).localeCompare(sortKey(b.name)));

export const isGeiss = (name: string | undefined) => !!name && /geiss/i.test(name);

export function butterchurnOptions(open: boolean) {
  return {
    importButterchurn: () => import("butterchurn"),
    getPresets: async () => presets,
    butterchurnOpen: open,
  };
}

// Webamp's TransitionType: 0 immediate, 1 default blend, 2 slow (user) blend.
const IMMEDIATE = 0;
const DEFAULT = 1;

export class MilkdropControl {
  geissOnly = false;
  private store: any = null;

  /** Redirects automatic preset changes while "Geiss Presets Only" is on. */
  middleware = (store: any) => {
    this.store = store;
    return (next: (a: any) => any) => (action: any) => {
      if (action?.type === "SELECT_PRESET_AT_INDEX" && this.geissOnly && !action.ytamp) {
        const state = store.getState().milkdrop;
        // The preset list overlay is open: the user picked this one.
        if (!state.overlay && !isGeiss(state.presets[action.index]?.name)) {
          this.random(action.transitionType ?? DEFAULT);
          return;
        }
      }
      return next(action);
    };
  };

  setGeissOnly(on: boolean) {
    this.geissOnly = on;
    const state = this.store?.getState().milkdrop;
    if (on && state && !isGeiss(state.presets[state.currentPresetIndex]?.name)) this.random(DEFAULT);
  }

  /** A random preset (a Geiss one in Geiss mode), never the current one. */
  random(transitionType = DEFAULT) {
    const state = this.store?.getState().milkdrop;
    if (!state?.presets.length) return;
    const candidates: number[] = [];
    state.presets.forEach((p: any, i: number) => {
      if (i !== state.currentPresetIndex && (!this.geissOnly || isGeiss(p.name))) candidates.push(i);
    });
    if (!candidates.length) return;
    this.select(candidates[Math.floor(Math.random() * candidates.length)], transitionType);
  }

  next() {
    this.step(1);
  }

  previous() {
    this.step(-1);
  }

  private step(dir: number) {
    const state = this.store?.getState().milkdrop;
    if (!state?.presets.length) return;
    const n = state.presets.length;
    let i = state.currentPresetIndex ?? 0;
    for (let k = 0; k < n; k++) {
      i = (i + dir + n) % n;
      if (!this.geissOnly || isGeiss(state.presets[i].name)) break;
    }
    this.select(i, IMMEDIATE);
  }

  private async select(index: number, transitionType: number) {
    const store = this.store;
    const preset = store.getState().milkdrop.presets[index];
    if (!preset) return;
    store.dispatch({ type: "PRESET_REQUESTED", index, addToHistory: true });
    if (preset.type === "UNRESOLVED") {
      try {
        const json = await preset.getPreset();
        store.dispatch({ type: "RESOLVE_PRESET_AT_INDEX", index, json });
      } catch (err) {
        console.error("could not load preset", preset.name, err);
        return;
      }
    }
    store.dispatch({ type: "SELECT_PRESET_AT_INDEX", index, transitionType, ytamp: true });
  }
}
