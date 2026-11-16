import { action, clock, connect, scrollText, slider } from "./common.js";
import { classicPlayer } from "./classic.js";

const get = (id) => document.getElementById(id);
const buttons = Object.fromEntries(
  Array.from(document.querySelectorAll("button[data-action]"), (button) => [button.dataset.action, button])
);
const display = document.querySelector(".display");
const track = get("track");
const artist = get("artist");
const art = get("artwork");
const play = get("play");
const seek = slider(get("seek"), "seek");
const volume = slider(get("volume"), "volume");
const skinMenu = get("skin-menu");
const importedSkin = get("imported-skin");
let selectedSkin = "sideband";
scrollText(get("marquee"), track);

art.addEventListener("error", () => { art.hidden = true; });

document.addEventListener("keydown", (event) => {
  if (event.code === "Space" && !event.repeat && event.target === document.body && !play.disabled) {
    event.preventDefault();
    action("toggle").catch(console.error);
  }
  if (event.key === "Escape" && skinMenu.open) {
    skinMenu.open = false;
    skinMenu.querySelector("summary").focus();
  }
});

document.addEventListener("click", (event) => {
  if (skinMenu.open && !skinMenu.contains(event.target)) skinMenu.open = false;
});

async function loadSkinCatalog() {
  const catalog = await window.__TAURI__.core.invoke("skin_catalog");
  const host = get("skin-catalog");
  host.replaceChildren();
  for (const [title, presets] of [
    ["Winamp defaults", catalog.filter((skin) => skin.isDefault)],
    ["Community classics", catalog.filter((skin) => !skin.isDefault)],
  ]) {
    const section = document.createElement("section");
    const heading = document.createElement("h2");
    heading.textContent = title;
    const grid = document.createElement("div");
    grid.className = "skin-grid";

    for (const preset of presets) {
      const button = document.createElement("button");
      button.type = "button";
      button.dataset.action = "skin:" + preset.id;
      button.setAttribute("aria-pressed", selectedSkin === preset.id);
      const preview = document.createElement("img");
      preview.src = "skins/" + preset.id + ".png";
      preview.alt = "";
      preview.width = 275;
      preview.height = 116;
      const label = document.createElement("span");
      label.textContent = preset.name;
      button.append(preview, label);
      if (preset.detail) {
        const detail = document.createElement("small");
        detail.textContent = preset.detail;
        button.append(detail);
      }
      grid.append(button);
    }
    section.append(heading, grid);
    host.append(section);
  }
}

skinMenu.addEventListener("toggle", () => {
  if (!skinMenu.open) return;
  const host = get("skin-catalog");
  if (host.childElementCount || host.dataset.loading === "true") return;
  host.dataset.loading = "true";
  loadSkinCatalog().catch((error) => {
    host.textContent = String(error);
  }).finally(() => {
    host.dataset.loading = "false";
  });
});

let classic = null;
let artwork = "";
function useSkin(skin) {
  classic?.destroy();
  document.body.dataset.classic = Boolean(skin);
  get("classic-view").hidden = !skin;
  classic = skin ? classicPlayer(get("classic-view"), skin) : null;
}

function render({ playback: state, queueVisible, notice, selectedSkin: currentSkin, importedSkin: importedName }) {
  const skinId = currentSkin || "sideband";
  const importedLabel = importedName || "";
  if (skinId !== selectedSkin || importedLabel !== (importedSkin.dataset.name || "")) {
    selectedSkin = skinId;
    importedSkin.dataset.name = importedLabel;
    importedSkin.hidden = !importedLabel;
    importedSkin.textContent = importedLabel;
    for (const button of skinMenu.querySelectorAll('button[data-action^="skin:"]')) {
      button.setAttribute("aria-pressed", button.dataset.action === "skin:" + selectedSkin);
    }
    buttons["default-skin"].setAttribute("aria-pressed", selectedSkin === "sideband");
  }
  display.dataset.playing = state.playing;
  const status = state.ad ? "ADVERTISEMENT" : state.playing ? "PLAYING" : state.title ? "PAUSED" :
    state.status === "loading" ? "CONNECTING" : state.status === "error" ? "UNAVAILABLE" :
    state.status === "ready" ? "SOURCE READY" : "IDLE";
  get("status").textContent = status;
  const title = state.title || (state.status === "error" ? "YouTube Music unavailable" : "No track loaded");
  if (track.textContent !== title) track.textContent = title;
  track.title = title;
  artist.textContent = state.artist || (state.title || state.status === "loading" ? "" :
    state.status === "error" ? "Retry or open YouTube Music" : "Open YouTube Music to choose a track");
  artist.title = state.artist || "";
  if (artwork !== state.art) {
    artwork = state.art;
    art.hidden = !artwork;
    if (artwork) art.src = artwork;
    else art.removeAttribute("src");
  }
  get("elapsed").textContent = clock(state.position);
  get("duration").textContent = state.duration ? clock(state.duration) : "--:--";
  seek(state.position, state.duration, state.seek);
  volume(state.canVolume ? state.volume : 0, 100, state.canVolume);
  buttons.previous.disabled = !state.previous;
  buttons.next.disabled = !state.next;
  buttons.shuffle.disabled = !state.canShuffle;
  buttons.shuffle.setAttribute("aria-pressed", state.shuffled);
  buttons.repeat.disabled = !state.canRepeat;
  buttons.repeat.setAttribute("aria-pressed", state.repeat === "all" || state.repeat === "one");
  const repeatLabel = "Repeat " + (state.repeat || "off");
  buttons.repeat.setAttribute("aria-label", repeatLabel);
  buttons.repeat.title = repeatLabel;
  get("repeat-one").hidden = state.repeat !== "one";
  play.disabled = !state.canPlay;
  const playLabel = state.playing ? "Pause" : "Play";
  play.setAttribute("aria-label", playLabel);
  play.title = playLabel;
  play.firstElementChild.className = "icon " + playLabel.toLowerCase();
  buttons.queue.setAttribute("aria-pressed", queueVisible);
  get("retry").hidden = state.status !== "error";
  get("notice").hidden = !notice;
  get("notice").textContent = notice || "";
  classic?.update(state, queueVisible);
}

connect(render, useSkin);
