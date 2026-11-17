import { invoke } from "@tauri-apps/api/core";

/**
 * The overlay window covers the whole screen but is transparent. Tell the Rust
 * side where the Winamp windows (and any open context menu) are, so only those
 * rectangles catch the mouse and everything else clicks through.
 */
export function trackHitRegions() {
  let last = "";
  // MilkDrop's desktop mode fills the screen behind the Winamp windows, so it
  // takes the whole overlay (right-click it to leave desktop mode).
  const selector = "#webamp .window, #webamp-context-menu ul, .webamp-desktop, .w98-window, .w98-dropdown-list";

  const frame = () => {
    const rects: number[][] = [];
    document.querySelectorAll(selector).forEach((el) => {
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) {
        rects.push([Math.floor(r.left), Math.floor(r.top), Math.ceil(r.width), Math.ceil(r.height)]);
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
  // if the cursor briefly leaves the window's rectangle.
  const capture = (captured: boolean) => invoke("set_pointer_captured", { captured }).catch(() => {});
  window.addEventListener("pointerdown", () => capture(true), true);
  window.addEventListener("pointerup", () => capture(false), true);
  window.addEventListener("pointercancel", () => capture(false), true);
  window.addEventListener("blur", () => {
    capture(false);
    // Clicking another app should dismiss an open Winamp context menu.
    document.body.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
}
