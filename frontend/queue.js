import { connect } from "./common.js";

const tracks = document.getElementById("tracks");
const empty = document.getElementById("empty");
const count = document.getElementById("count");
const dock = document.querySelector('[data-action="dock"]');

function useSkin(skin) {
  document.body.dataset.classic = Boolean(skin);
  for (const name of ["normal", "current", "normalbg", "selectedbg"]) {
    const color = skin?.colors[name];
    if (color) document.body.style.setProperty("--playlist-" + name, color);
    else document.body.style.removeProperty("--playlist-" + name);
  }
  const banner = document.getElementById("playlist-art");
  const artwork = skin?.images.pledit;
  banner.hidden = !artwork;
  if (artwork) banner.style.backgroundImage = 'url("' + artwork + '")';
  else banner.style.removeProperty("background-image");
}

function span(text, className) {
  const node = document.createElement("span");
  node.textContent = text;
  node.className = className || "";
  return node;
}

let previous = "";
function render({ playback: state, docked }) {
  dock.textContent = docked ? "Undock queue" : "Dock queue";
  dock.setAttribute("aria-pressed", docked);
  const queue = state.queue || [];
  const fingerprint = JSON.stringify([state.ad, queue]);
  if (fingerprint === previous) return;
  previous = fingerprint;
  const index = Number(document.activeElement?.dataset?.value);
  tracks.replaceChildren(...queue.map((track, index) => {
    const row = document.createElement("li");
    const button = document.createElement("button");
    button.type = "button";
    button.dataset.action = "select";
    button.dataset.value = index;
    button.disabled = state.ad;
    button.setAttribute("aria-current", track.active);
    const thumb = document.createElement(track.art ? "img" : "span");
    if (track.art) {
      thumb.src = track.art;
      thumb.alt = "";
      thumb.loading = "lazy";
    } else thumb.className = "thumb";
    const label = span("", "text");
    label.append(span(track.title || "Untitled track"));
    if (track.artist) label.append(span(track.artist));
    button.append(span(String(index + 1).padStart(2, "0"), "number"), thumb, label);
    row.append(button);
    return row;
  }));
  if (Number.isInteger(index)) tracks.children[index]?.firstElementChild?.focus({ preventScroll: true });
  count.textContent = queue.length;
  empty.hidden = queue.length > 0;
  count.hidden = queue.length === 0;
  empty.textContent = state.title ? "Open Up next in YouTube Music to see the queue." :
    "Start playback in YouTube Music to see the queue.";
}

connect(render, useSkin);
