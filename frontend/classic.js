import { clock, scrollText, slider } from "./common.js";

const image = (value) => value ? 'url("' + value + '")' : "";

export function classicPlayer(host, skin) {
  const abort = new AbortController();
  const face = document.createElement("div");
  face.className = "classic-face";
  face.title = skin.name;
  host.append(face);

  function part(tag, left, top, width, height, className) {
    const el = document.createElement(tag);
    el.className = className;
    Object.assign(el.style, {
      left: left + "px", top: top + "px", width: width + "px", height: height + "px",
    });
    face.append(el);
    return el;
  }

  function sprite(el, sheet, x = 0, y = 0) {
    el.style.backgroundImage = image(skin.images[sheet]);
    el.style.backgroundPosition = -x + "px " + -y + "px";
  }

  const titlebar = part("div", 0, 0, 275, 14, "sprite");
  sprite(face, "main");
  if (skin.images.titlebar) sprite(titlebar, "titlebar", 27);

  function key(operation, label, x, y, width, height, sheet, sx, sy, fallback) {
    const button = part("button", x, y, width, height, "sprite");
    button.type = "button";
    button.dataset.action = operation;
    button.setAttribute("aria-label", label);
    button.title = label;
    sprite(button, sheet, sx, sy);
    if (!skin.images[sheet]) {
      button.classList.add("classic-fallback");
      button.textContent = fallback;
    }
    return button;
  }

  function range(operation, label, x, y, width, height, sheet, thumbWidth, thumbX, thumbY, step) {
    const backing = part("div", x, y, width, height, "sprite");
    sprite(backing, sheet);
    const input = part("input", x, y, width, height, "skin-range");
    input.type = "range";
    input.min = 0;
    input.max = 100;
    input.step = step;
    input.setAttribute("aria-label", label);
    const thumbHeight = operation === "volume" ? 11 : height;
    input.style.setProperty("--thumb-width", thumbWidth + "px");
    input.style.setProperty("--thumb-height", thumbHeight + "px");
    input.style.setProperty("--thumb-position", -thumbX + "px " + -thumbY + "px");
    const [sheetWidth, sheetHeight] = skin.dimensions[sheet] || [0, 0];
    if (sheetWidth >= thumbX + thumbWidth && sheetHeight >= thumbY + thumbHeight) {
      input.style.setProperty("--thumb-image", image(skin.images[sheet]));
    }
    if (!skin.images[sheet]) backing.classList.add("classic-fallback");
    return { input, backing, update: slider(input, operation, abort.signal) };
  }

  const indicator = part("div", 24, 28, 9, 9, "sprite");
  const title = part("div", 111, 27, 153, 9, "bitmap-text");
  const titleContent = document.createElement("div");
  title.append(titleContent);
  const stopScroll = scrollText(title, titleContent, 20);
  const digits = part("div", 48, 26, 59, 13, "digits");

  const seek = range("seek", "Playback position", 16, 72, 248, 10, "posbar", 29, 248, 0, .1);
  const volume = range("volume", "Volume", 107, 57, 68, 13, "volume", 14, 15, 422, 1);
  const previous = key("previous", "Previous track", 16, 88, 23, 18, "cbuttons", 0, 0, "◀");
  const play = key("play", "Play", 39, 88, 23, 18, "cbuttons", 23, 0, "▶");
  const pause = key("pause", "Pause", 62, 88, 23, 18, "cbuttons", 46, 0, "Ⅱ");
  const stop = key("stop", "Stop", 85, 88, 23, 18, "cbuttons", 69, 0, "■");
  const next = key("next", "Next track", 108, 88, 22, 18, "cbuttons", 92, 0, "▶");
  key("library", "Open YouTube Music", 136, 89, 22, 16, "cbuttons", 114, 0, "↗");
  const shuffle = key("shuffle", "Shuffle queue", 164, 89, 47, 15, "shufrep", 28, 0, "SHUF");
  const repeat = key("repeat", "Cycle repeat", 210, 89, 28, 15, "shufrep", 0, 0, "REP");
  const queue = key("queue", "Toggle queue", 242, 58, 23, 12, "shufrep", 23, 61, "PL");

  let lastText;
  function bitmapText(text) {
    if (text === lastText) return;
    lastText = text;
    title.title = text;
    title.setAttribute("aria-label", text);
    if (!skin.images.text) {
      titleContent.textContent = text;
      return;
    }
    const second = "0123456789 .:()-'!_+\\/[]^&%,=$#";
    const elements = Array.from(text.normalize("NFKD").toLowerCase().replace(/\p{M}/gu, ""), (char) => {
      const glyph = document.createElement("i");
      glyph.setAttribute("aria-hidden", "true");
      if (/^[a-z]$/.test(char)) sprite(glyph, "text", (char.charCodeAt(0) - 97) * 5, 0);
      else if (char === " ") sprite(glyph, "text", 150, 0);
      else if (second.includes(char)) sprite(glyph, "text", second.indexOf(char) * 5, 6);
      else sprite(glyph, "text", 15, 12);
      return glyph;
    });
    titleContent.replaceChildren(...elements);
  }

  let lastTime;
  function bitmapTime(time) {
    if (time === lastTime) return;
    lastTime = time;
    const font = skin.images.nums_ex ? "nums_ex" : "numbers";
    digits.setAttribute("aria-label", time);
    if (!skin.images[font]) {
      digits.textContent = time;
      return;
    }
    digits.replaceChildren(...Array.from(time.slice(-5), (char) => {
      const glyph = document.createElement(char === ":" ? "span" : "i");
      glyph.setAttribute("aria-hidden", "true");
      if (char !== ":") sprite(glyph, font, Number(char) * 9);
      return glyph;
    }));
  }

  const resize = new ResizeObserver(() => {
    face.style.zoom = host.clientWidth >= 550 && host.clientHeight >= 232 ? "2" : "1";
  });
  resize.observe(host);

  return {
    update(state, queueVisible) {
      bitmapText([state.title || "No track loaded", state.artist].filter(Boolean).join(" - "));
      bitmapTime(clock(state.position));
      sprite(indicator, "playpaus", state.playing ? 0 : state.title ? 9 : 18);
      seek.update(state.position, state.duration, state.seek);
      const volumeValue = state.canVolume ? state.volume : 0;
      volume.update(volumeValue, 100, state.canVolume);
      sprite(volume.backing, "volume", 0, 15 * Math.round(27 * volumeValue / 100));
      previous.disabled = !state.previous;
      play.disabled = !state.canPlay;
      pause.disabled = !state.canPlay;
      stop.disabled = !state.canPlay || state.ad;
      next.disabled = !state.next;
      shuffle.disabled = !state.canShuffle;
      shuffle.setAttribute("aria-pressed", state.shuffled);
      sprite(shuffle, "shufrep", 28, state.shuffled ? 30 : 0);
      repeat.disabled = !state.canRepeat;
      repeat.setAttribute("aria-pressed", state.repeat === "all" || state.repeat === "one");
      queue.setAttribute("aria-pressed", queueVisible);
      sprite(repeat, "shufrep", 0, state.repeat === "all" || state.repeat === "one" ? 30 : 0);
      sprite(queue, "shufrep", 23, queueVisible ? 73 : 61);
    },
    destroy() {
      abort.abort();
      stopScroll();
      resize.disconnect();
      face.remove();
    },
  };
}
