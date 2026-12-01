import { invoke } from "@tauri-apps/api/core";

/**
 * Double size, done as a 2x page zoom of the whole overlay.
 *
 * Webamp's own mode puts the main and EQ windows on a GPU layer and scales
 * them with `transform: scale(2)`. WebKit draws that layer at 1x and the GPU
 * stretches it with bilinear filtering, so every pixel edge goes soft; and the
 * playlist stays at 1x. A page zoom (WKWebView pageZoom) lays out and draws
 * every window, the playlist and MilkDrop included, natively at twice the
 * size, so pixels stay hard. Mouse coordinates and layout stay consistent
 * because everything, Webamp included, still works in CSS pixels.
 *
 * Webamp itself therefore always runs at "1x": its double-size toggle
 * (Ctrl+D, the clutter bar's D, the context menu) is caught by `middleware`
 * and turned into a zoom change, and the D button and menu check mark are
 * lit by hand.
 */

type Store = { getState(): any; dispatch(a: any): any };

let zoom = 1;
let store: Store | null = null;

/** CSS pixels → screen points. */
export const getZoom = () => zoom;

export function initDoubleSize(s: Store, initialZoom: number) {
  store = s;
  setZoom(initialZoom);
  // Webamp re-renders the D button and builds the context menu on the fly;
  // keep their "on" state in step with the zoom.
  let pending = false;
  new MutationObserver(() => {
    if (pending) return;
    pending = true;
    requestAnimationFrame(() => {
      pending = false;
      syncIndicators();
    });
  }).observe(document.body, { childList: true, subtree: true });
}

function setZoom(z: number) {
  zoom = z;
  invoke("set_overlay_zoom", { zoom: z }).catch(() => {});
  document.documentElement.classList.toggle("doubled", z === 2);
  syncIndicators();
}

function syncIndicators() {
  const on = zoom === 2;
  document.querySelectorAll("#webamp #button-d").forEach((el) => el.classList.toggle("selected", on));
  document.querySelectorAll("#webamp-context-menu li").forEach((li) => {
    if (li.textContent?.startsWith("Double Size")) li.classList.toggle("checked", on);
  });
}

/**
 * Switch between 1x and 2x, keeping the main window's top-left corner where
 * it is on screen and every other window at the same offset from it (so
 * docked windows stay docked).
 */
export function toggleDoubleSize() {
  if (!store) return;
  const next = zoom === 2 ? 1 : 2;
  const gen = store.getState().windows.genWindows;
  const anchor = gen.main.position;
  const main = { x: Math.round((anchor.x * zoom) / next), y: Math.round((anchor.y * zoom) / next) };
  const positions: Record<string, { x: number; y: number }> = {};
  for (const [id, w] of Object.entries<any>(gen)) {
    positions[id] = { x: main.x + (w.position.x - anchor.x), y: main.y + (w.position.y - anchor.y) };
  }
  store.dispatch({ type: "UPDATE_WINDOW_POSITIONS", positions, absolute: true });
  // Webamp moves windows back on screen when the zoom changes the viewport.
  setZoom(next);
}

/** Redux middleware: Webamp's own double-size toggle becomes the zoom toggle. */
export const doubleSizeMiddleware = () => (next: (a: any) => any) => (action: any) => {
  if (action?.type === "TOGGLE_DOUBLESIZE_MODE") {
    // Webamp's thunk re-applies the old positions right after this action;
    // move the windows once it is done.
    setTimeout(toggleDoubleSize, 0);
    return;
  }
  return next(action);
};
