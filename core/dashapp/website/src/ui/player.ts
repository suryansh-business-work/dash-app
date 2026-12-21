// The home films: our own controls on a <video>, the floating mini player and the slider between them. Loaded only where
// they are.
import { cueText, formatTime, keyAction, nextDock, nextSpeed, percent, slideAt, type Action, type Dock, type DockEvent } from '../scripts/player';
import { createTranscript, type Film, type Transcript } from './transcript';

type Player = { leave: () => void; film: Film };

/** A button's name, and the tooltip that says it with its key. */
function label(button: HTMLButtonElement, name: string, key?: string): void {
  button.setAttribute('aria-label', name);
  button.dataset['tip'] = key ? `${name} (${key})` : name;
}

const still = () => globalThis.matchMedia('(prefers-reduced-motion: reduce)').matches;
const HIDDEN_BELOW = { transform: 'translateY(110%)', opacity: 0 };
const SHOWN = { transform: 'none', opacity: 1 };

function bindPlayer(root: HTMLElement, track: (event: string) => void, transcript: Transcript): Player {
  const q = <T extends HTMLElement>(selector: string) => root.querySelector<T>(selector)!;
  const video = q<HTMLVideoElement>('video');
  const bar = q('[data-bar]');
  const big = q<HTMLButtonElement>('[data-big]');
  const cue = q('[data-cue]');
  const seek = q<HTMLInputElement>('[data-seek]');
  const volume = q<HTMLInputElement>('[data-volume]');
  const play = q<HTMLButtonElement>('[data-play]');
  const mute = q<HTMLButtonElement>('[data-mute]');
  const captions = q<HTMLButtonElement>('[data-captions]');
  const speed = q<HTMLButtonElement>('[data-speed]');
  const full = q<HTMLButtonElement>('[data-full]');
  const dockBar = q('[data-dock]');
  const dockPlay = q<HTMLButtonElement>('[data-dock-play]');
  const minimize = q<HTMLButtonElement>('[data-min]');
  const close = q<HTMLButtonElement>('[data-close]');
  const mini = q<HTMLButtonElement>('[data-mini]');
  const lines = q<HTMLButtonElement>('[data-transcript-toggle]');
  const slide = root.parentElement!;
  const film: Film = { video, name: q('.player__title').textContent, srt: q('a[download]').getAttribute('href')! };

  video.controls = false;
  bar.hidden = false;
  big.hidden = false;

  // Captions: the browser reads the track, we draw it, so it never sits under the controls.
  const text = video.textTracks[0];
  let showCaptions = true;
  const drawCue = () => {
    const active = text?.activeCues?.[0] as VTTCue | undefined;
    cue.textContent = active ? cueText(active.text) : '';
    cue.hidden = !showCaptions || !cue.textContent || video.ended;
  };
  if (text) {
    text.mode = 'hidden';
    text.addEventListener('cuechange', drawCue);
  }

  // The controls fade while the film plays and nothing moves over it.
  let timer = 0;
  const wake = () => {
    root.classList.remove('is-idle');
    window.clearTimeout(timer);
    if (!video.paused) timer = window.setTimeout(() => root.classList.add('is-idle'), 2500);
  };
  root.addEventListener('pointermove', wake);
  root.addEventListener('pointerdown', wake);
  root.addEventListener('focusin', wake);

  const toggle = () => {
    if (video.paused) void video.play().catch(() => { big.hidden = false; });
    else video.pause();
  };
  const paint = () => {
    const at = percent(video.currentTime, video.duration);
    seek.value = String(at);
    seek.style.setProperty('--at', `${at}%`);
    q('[data-now]').textContent = formatTime(video.currentTime);
  };
  const showPlaying = (playing: boolean) => {
    for (const button of [play, dockPlay]) {
      button.classList.toggle('is-playing', playing);
      label(button, playing ? 'Pause' : 'Play', 'K');
    }
  };
  const silent = () => video.muted || video.volume === 0;

  // Floating at the bottom while the film plays and its place in the page is out of sight.
  let dock: Dock = 'inline';
  const animate = (frames: Keyframe[]) => root.animate(frames, { duration: still() ? 0 : 320, easing: 'cubic-bezier(0.2, 0.8, 0.2, 1)' });
  const setDock = (next: Dock) => {
    if (next === dock) return;
    const arriving = dock === 'inline';
    dock = next;
    root.classList.toggle('is-mini', dock !== 'inline');
    root.classList.toggle('is-minimized', dock === 'minimized');
    dockBar.hidden = dock === 'inline';
    label(minimize, dock === 'minimized' ? 'Expand' : 'Minimize');
    label(mini, dock === 'inline' ? 'Mini player' : 'Back to page', 'I');
    if (dock !== 'inline') animate([arriving ? HIDDEN_BELOW : { transform: 'translateY(1rem)', opacity: 0 }, SHOWN]);
  };
  const move = (event: DockEvent) => setDock(nextDock(dock, event, !video.paused));
  // The slide keeps the player's place in the page, so it is what is watched.
  new IntersectionObserver((entries) => move(entries.at(-1)!.intersectionRatio < 0.35 ? 'out' : 'in'), { threshold: 0.35 })
    .observe(slide);
  const pin = () => {
    const docked = dock !== 'inline';
    if (document.fullscreenElement) void document.exitFullscreen();
    move('pin');
    // Back to the page means to where the film is.
    if (docked) slide.scrollIntoView({ block: 'nearest', behavior: still() ? 'instant' : 'smooth' });
  };
  const read = () => {
    if (document.fullscreenElement) void document.exitFullscreen();
    transcript.toggle(film);
  };

  // A move of the seek bar made before the film's length is known waits here.
  let wanted: number | null = null;
  const jump = (at: number) => { video.currentTime = (at / 100) * video.duration; };
  video.addEventListener('loadedmetadata', () => {
    q('[data-total]').textContent = formatTime(video.duration);
    if (wanted !== null) jump(wanted);
    wanted = null;
  });
  video.addEventListener('timeupdate', paint);
  video.addEventListener('play', () => { showPlaying(true); big.hidden = true; wake(); track('video_play'); });
  video.addEventListener('pause', () => { showPlaying(false); wake(); });
  video.addEventListener('ended', () => { big.hidden = false; drawCue(); track('video_end'); });
  video.addEventListener('volumechange', () => {
    mute.classList.toggle('is-muted', silent());
    label(mute, silent() ? 'Unmute' : 'Mute', 'M');
    volume.value = String(video.muted ? 0 : video.volume);
  });

  const skip = (seconds: number) => {
    video.currentTime = Math.max(0, video.currentTime + seconds);
    wake();
  };
  const actions: Record<Action, () => void> = {
    toggle,
    back: () => skip(-5),
    forward: () => skip(5),
    mute: () => {
      const wasSilent = silent();
      video.muted = !wasSilent;
      if (wasSilent && video.volume === 0) video.volume = 1;
    },
    captions: () => {
      showCaptions = !showCaptions;
      captions.setAttribute('aria-pressed', String(showCaptions));
      drawCue();
    },
    fullscreen: () => {
      if (document.fullscreenElement) void document.exitFullscreen();
      else if (root.requestFullscreen) void root.requestFullscreen();
      // iPhones only let the video itself go full screen.
      else (video as HTMLVideoElement & { webkitEnterFullscreen?: () => void }).webkitEnterFullscreen?.();
    },
    mini: pin,
    transcript: read,
  };

  big.addEventListener('click', toggle);
  video.addEventListener('click', toggle);
  play.addEventListener('click', toggle);
  dockPlay.addEventListener('click', toggle);
  mini.addEventListener('click', pin);
  lines.addEventListener('click', read);
  minimize.addEventListener('click', () => move('minimize'));
  close.addEventListener('click', () => {
    video.pause();
    void animate([SHOWN, HIDDEN_BELOW]).finished.then(() => {
      move('close');
      video.focus({ preventScroll: true });
    });
  });
  mute.addEventListener('click', actions.mute);
  captions.addEventListener('click', actions.captions);
  full.addEventListener('click', actions.fullscreen);
  speed.addEventListener('click', () => {
    video.playbackRate = nextSpeed(video.playbackRate);
    video.defaultPlaybackRate = video.playbackRate;
    speed.textContent = `${video.playbackRate}×`;
  });
  seek.addEventListener('input', () => {
    if (Number.isFinite(video.duration)) {
      jump(Number(seek.value));
      return;
    }
    wanted = Number(seek.value);
    // Fetch the length, unless the film is loading already: load() would stop a film that was just started.
    if (video.paused && video.networkState !== HTMLMediaElement.NETWORK_LOADING) {
      video.preload = 'metadata';
      video.load();
    }
  });
  volume.addEventListener('input', () => {
    video.volume = Number(volume.value);
    video.muted = video.volume === 0;
  });
  root.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const action = keyAction(e.key, (e.target as Element).matches('button, input, a'));
    if (!action) return;
    e.preventDefault();
    actions[action]();
  });

  return {
    film,
    leave: () => {
      video.pause();
      setDock('inline');
    },
  };
}

export function initShowcase(showcase: HTMLElement, track: (event: string) => void): void {
  const slides = [...showcase.querySelectorAll<HTMLElement>('[data-slide]')];
  const tabs = [...showcase.querySelectorAll<HTMLButtonElement>('[data-tab]')];
  const transcript = createTranscript(showcase);
  const players = slides.map((slide) => bindPlayer(slide.querySelector<HTMLElement>('[data-player]')!, track, transcript));
  let current = 0;

  const show = (index: number, focus = false) => {
    players[current]!.leave();
    current = index;
    transcript.follow(players[current]!.film);
    slides.forEach((slide, i) => slide.classList.toggle('is-active', i === index));
    tabs.forEach((tab, i) => {
      tab.setAttribute('aria-selected', String(i === index));
      tab.tabIndex = i === index ? 0 : -1;
    });
    if (focus) tabs[index]!.focus();
  };

  tabs.forEach((tab, i) => {
    tab.addEventListener('click', () => show(i));
    tab.addEventListener('keydown', (e) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      show(slideAt(i, step, tabs.length), true);
    });
  });
  showcase.querySelector('[data-prev]')?.addEventListener('click', () => show(slideAt(current, -1, slides.length)));
  showcase.querySelector('[data-next]')?.addEventListener('click', () => show(slideAt(current, 1, slides.length)));
  showcase.querySelector<HTMLElement>('[data-nav]')!.hidden = false;
  showcase.classList.add('is-ready');
}
