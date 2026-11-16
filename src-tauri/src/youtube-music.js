function youtubeMusic(request) {
  if (location.origin !== "https://music.youtube.com") return null;

  const find = (selector, root = document) => root?.querySelector(selector);
  const bar = find("ytmusic-player-bar, ytmusic-miniplayer") || null;
  const page = find("ytmusic-player-page");
  const layout = find("ytmusic-app-layout");
  const movie = find("#movie_player");
  const api = layout?.playerApi || bar?.playerApi || movie;
  const media = find("video.html5-main-video, audio.html5-main-video, ytmusic-player video");
  const data = api?.getVideoData?.() || {};
  const details = api?.getPlayerResponse?.()?.videoDetails || {};
  const metadata = navigator.mediaSession?.metadata;
  const playerState = api?.getPlayerState?.();
  const position = api?.getCurrentTime?.() ?? media?.currentTime;
  const duration = api?.getDuration?.() ?? media?.duration;
  const ad = Boolean(movie?.matches(".ad-showing, .ad-interrupting") ||
    find("ytmusic-player[ad-playing]") || api?.isAdPlaying?.());
  const hasMedia = Boolean(data.video_id || details.videoId || (media && media.readyState > 0));
  const playing = typeof playerState === "number"
    ? playerState === 1 || (playerState === 3 && media?.paused === false)
    : media?.paused === false && !media.ended;

  const controls = find("ytmusic-wiz-player-controls") || null;
  const control = (selector) => find(selector, controls) || find(selector, bar);
  const previous = control(".previous-button, #previous-button, [aria-label='Previous']");
  const next = control(".next-button, #next-button, [aria-label='Next']");
  const play = control(".play-pause-button, #play-pause-button, [aria-label='Play'], [aria-label='Pause']");
  const shuffle = control(".shuffle, .shuffle-button, #shuffle, [aria-label^='Shuffle']") ||
    find("button[aria-label='Shuffle'], button[aria-label='Shuffle on'], button[aria-label='Shuffle off']");
  const repeat = control(".repeat, .repeat-button, #repeat, [aria-label^='Repeat']") ||
    find("button[aria-label^='Repeat ']");
  const queue = find("ytmusic-player-queue");
  const queueManager = queue?.queue || bar?.queue;
  const entries = Array.from((queue || document).querySelectorAll("ytmusic-player-queue-item")).slice(0, 300);
  const usable = (element) => Boolean(element && !element.disabled && element.getAttribute("aria-disabled") !== "true");
  const canPlay = hasMedia && (usable(play) || typeof api?.pauseVideo === "function" || Boolean(media));
  const canVolume = hasMedia && (typeof api?.setVolume === "function" || Boolean(media));
  const canSeek = hasMedia && !ad && Number.isFinite(duration) && duration > 0 &&
    (typeof api?.seekTo === "function" || Boolean(media?.seekable.length));
  const canPrevious = hasMedia && !ad && (previous ? usable(previous) : typeof api?.previousVideo === "function");
  const canNext = hasMedia && !ad && (next ? usable(next) : typeof api?.nextVideo === "function");
  const canShuffle = hasMedia && !ad && (usable(shuffle) || typeof queueManager?.shuffle === "function");
  const canRepeat = hasMedia && !ad && (repeat ? usable(repeat) : typeof bar?.onRepeatButtonClick === "function");

  if (request) {
    const { action, value } = request;
    switch (action) {
      case "toggle":
      case "play":
      case "pause": {
        if (!canPlay) break;
        const wantsPlay = action === "toggle" ? !playing : action === "play";
        if (wantsPlay === playing) break;
        if (usable(play)) play.click();
        else if (wantsPlay && api?.playVideo) api.playVideo();
        else if (!wantsPlay && api?.pauseVideo) api.pauseVideo();
        else if (wantsPlay) media?.play()?.catch(() => {});
        else media?.pause();
        break;
      }
      case "stop":
        if (canPlay && !ad) {
          if (playing && usable(play)) play.click();
          else if (playing && api?.pauseVideo) api.pauseVideo();
          else if (playing) media?.pause();
          if (canSeek && api?.seekTo) api.seekTo(0, true);
          else if (canSeek) media.currentTime = 0;
        }
        break;
      case "previous":
        if (canPrevious) {
          if (usable(previous)) previous.click();
          else api.previousVideo();
        }
        break;
      case "next":
        if (canNext) {
          if (usable(next)) next.click();
          else api.nextVideo();
        }
        break;
      case "seek":
        if (canSeek) {
          const time = Math.min(duration, Math.max(0, value));
          if (api?.seekTo) api.seekTo(time, true);
          else media.currentTime = time;
        }
        break;
      case "volume":
        if (canVolume) {
          if (bar?.updateVolume) bar.updateVolume(value);
          else if (api?.setVolume) {
            if (value > 0 && api.isMuted?.()) api.unMute?.();
            api.setVolume(value);
          } else {
            if (value > 0) media.muted = false;
            media.volume = value / 100;
          }
        }
        break;
      case "shuffle":
        if (canShuffle) {
          if (usable(shuffle)) shuffle.click();
          else queueManager.shuffle();
        }
        break;
      case "repeat":
        if (canRepeat) {
          if (usable(repeat)) repeat.click();
          else bar.onRepeatButtonClick();
        }
        break;
      case "select":
        if (hasMedia && !ad) {
          const row = entries[value] || null;
          const target = find(".song-title, .title, #song-title", row) || row;
          target?.click();
        }
        break;
    }
    return null;
  }

  const clean = (value) => typeof value === "string" ? value.trim().slice(0, 256) : "";
  const text = (selector, root) => clean(find(selector, root)?.textContent);
  const art = (value) => {
    if (!value) return "";
    try {
      const url = new URL(value, location.href);
      if (url.protocol === "https:" && (url.hostname.endsWith(".googleusercontent.com") ||
        url.hostname.endsWith(".ytimg.com"))) return url.href.slice(0, 1024);
    } catch {}
    return "";
  };
  const current = page?.currentItem || bar?.currentItem;
  const thumb = details.thumbnail?.thumbnails?.at(-1);
  const trackTitle = text(".title, .song-title", bar) || clean(metadata?.title) ||
    clean(current?.title?.runs?.[0]?.text) || clean(data.title) || clean(details.title);
  const artist = clean(metadata?.artist) || clean(current?.longBylineText?.runs?.[0]?.text) ||
    clean(data.author) || clean(details.author) || text(".byline, .subtitle", bar);
  const artwork = art(find(".thumbnail-image, .image", bar)?.src) ||
    art(metadata?.artwork?.at(-1)?.src) || art(thumb?.url);
  const muted = api?.isMuted?.() ?? media?.muted;
  const volume = muted ? 0 : (api?.getVolume?.() ?? (media ? media.volume * 100 : 100));
  const repeatMode = repeat?.getAttribute("title") || repeat?.getAttribute("aria-label") ||
    repeat?.getAttribute("repeat-mode") || bar?.repeatMode || queueManager?.getRepeatMode?.() || "";
  const repeatLabel = String(repeatMode).toLowerCase();
  const unsupported = !layout && document.title.toLowerCase().includes("deprecated");
  return {
    status: unsupported ? "error" : layout ? "ready" : "loading",
    title: ad ? "Advertisement" : hasMedia ? trackTitle : "",
    artist: hasMedia && !ad ? artist : "",
    art: hasMedia && !ad ? artwork : "",
    playing, ad, seek: canSeek, previous: canPrevious, next: canNext,
    shuffled: shuffle?.getAttribute("aria-pressed") === "true",
    canPlay, canVolume, canShuffle, canRepeat,
    repeat: repeatLabel.includes("one") ? "one" : repeatLabel.includes("all") ? "all" : "off",
    position: Number.isFinite(position) && position >= 0 ? position : 0,
    duration: Number.isFinite(duration) && duration >= 0 ? duration : 0,
    volume: Number.isFinite(volume) ? Math.round(Math.max(0, Math.min(100, volume))) : 100,
    queue: entries.map((row) => ({
      title: text(".song-title, #song-title, .title", row),
      artist: text(".byline, #byline, .subtitle", row),
      art: art(find("img", row)?.currentSrc || find("img", row)?.src),
      active: row.matches("[selected]:not([selected='false']), [active]:not([active='false']), [aria-current='true']")
    })),
  };
}
