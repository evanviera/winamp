import { invoke } from "@tauri-apps/api/core";
import { getZoom } from "./doubleSize";

/**
 * The overlay window covers the whole screen but is transparent. Tell the Rust
 * side where the Winamp windows (and any open context menu) are, so only those
 * rectangles catch the mouse and everything else clicks through.
 */
export function trackHitRegions() {
  let last = "";
  // MilkDrop's desktop mode fills the screen behind the Winamp windows, so it
  // takes the whole overlay (right-click it to leave desktop mode).
  const selector = "#webamp .window, #webamp-context-menu ul, .webamp-desktop";

  const frame = () => {
    const rects: number[][] = [];
    // CSS pixels → screen points (double size zooms the overlay 2x).
    const z = getZoom();
    document.querySelectorAll(selector).forEach((el) => {
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) {
        rects.push([Math.floor(r.left * z), Math.floor(r.top * z), Math.ceil(r.width * z), Math.ceil(r.height * z)]);
      }
    });
    const sig = JSON.stringify(rects);
    if (sig !== last) {
      last = sig;
      invoke("set_hit_regions", { rects }).catch(() => {});
    }
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);

  // While a button is held (dragging a window or slider), keep the mouse even
  // if the cursor briefly leaves the window's rectangle. A press on a title
  // bar (Webamp marks those "draggable") may carry the windows onto another
  // display, so the Rust side then moves the overlay to follow the cursor.
  const capture = (captured: boolean, windowDrag = false) =>
    invoke("set_pointer_captured", { captured, windowDrag }).catch(() => {});
  window.addEventListener(
    "pointerdown",
    (e) => {
      const target = e.target as Element | null;
      const windowDrag = !!target?.classList?.contains("draggable") && !!target.closest("#webamp");
      capture(true, windowDrag);
    },
    true,
  );
  window.addEventListener("pointerup", () => capture(false), true);
  window.addEventListener("pointercancel", () => capture(false), true);
  window.addEventListener("blur", () => {
    capture(false);
    // Clicking another app should dismiss an open Winamp context menu.
    document.body.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
}
