const invoke = window.__TAURI__.core.invoke;
export const action = (action, value = null) => invoke("player_action", { action, value });

export function connect(render, renderSkin) {
  let skinRevision;
  let timer;
  async function update() {
    clearTimeout(timer);
    try {
      const snapshot = await invoke("snapshot");
      document.documentElement.dataset.theme = snapshot.theme;
      if (skinRevision !== snapshot.skinRevision) {
        const skin = snapshot.skin ? await invoke("skin_art") : null;
        renderSkin(skin);
        skinRevision = snapshot.skinRevision;
      }
      render(snapshot);
    } catch (error) {
      const notice = document.querySelector("#notice");
      if (notice) {
        notice.hidden = false;
        notice.textContent = String(error);
      }
    } finally {
      timer = setTimeout(update, 450);
    }
  }

  document.addEventListener("click", async (event) => {
    const button = event.target.closest("button[data-action]");
    if (!button) return;
    try {
      await action(button.dataset.action, button.dataset.value == null ? null : Number(button.dataset.value));
    } catch (error) {
      const notice = document.querySelector("#notice");
      if (notice) {
        notice.hidden = false;
        notice.textContent = String(error);
      }
    }
    const menu = button.closest("details");
    if (menu) menu.open = false;
  });
  update();
}

export function clock(seconds) {
  const whole = Math.max(0, Math.floor(seconds || 0));
  const minutes = String(Math.floor(whole / 60)).padStart(2, "0");
  return minutes + ":" + String(whole % 60).padStart(2, "0");
}

const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");
export function scrollText(view, content, pixelsPerSecond = 28) {
  let previousDistance = -1;
  let animation;
  function refresh() {
    const distance = Math.max(0, content.scrollWidth - view.clientWidth + 1);
    if (distance === previousDistance) return;
    previousDistance = distance;
    animation?.cancel();
    if (distance <= 1 || reduceMotion.matches || !view.clientWidth) return;
    const shift = "translateX(" + -distance + "px)";
    const travel = distance / pixelsPerSecond * 1000;
    const duration = travel + 2800;
    animation = content.animate([
      { transform: "translateX(0)", offset: 0 },
      { transform: "translateX(0)", offset: 1200 / duration },
      { transform: shift, offset: (1200 + travel) / duration },
      { transform: shift, offset: 1 },
    ], { duration, iterations: Infinity });
  }
  const observer = new ResizeObserver(refresh);
  observer.observe(view);
  observer.observe(content);
  return () => {
    observer.disconnect();
    animation?.cancel();
  };
}

export function slider(input, operation, signal) {
  let dragging = false;
  let pendingUntil = 0;
  input.addEventListener("pointerdown", () => { dragging = true; });
  window.addEventListener("pointerup", () => { dragging = false; }, { signal });
  window.addEventListener("pointercancel", () => { dragging = false; }, { signal });
  const fill = () => input.style.setProperty("--fill", (100 * Number(input.value) / Number(input.max)) + "%");
  input.addEventListener("input", fill);
  input.addEventListener("change", () => {
    pendingUntil = Date.now() + 1100;
    action(operation, Number(input.value)).catch(console.error);
  });
  return (value, max, enabled) => {
    input.disabled = !enabled;
    if (dragging || Date.now() < pendingUntil) return;
    input.max = max > 0 ? max : 1;
    input.value = value;
    fill();
  };
}
