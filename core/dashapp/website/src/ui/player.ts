// The home films: our own controls on a <video>, and the slider between them. Loaded only where they are.
import { cueText, formatTime, keyAction, nextSpeed, percent, slideAt, type Action } from '../scripts/player';

type Player = { pause: () => void };

function bindPlayer(root: HTMLElement, track: (event: string) => void): Player {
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
  // A move of the seek bar made before the film's length is known waits here.
  let wanted: number | null = null;
  const jump = (at: number) => { video.currentTime = (at / 100) * video.duration; };
  video.addEventListener('loadedmetadata', () => {
    q('[data-total]').textContent = formatTime(video.duration);
    if (wanted !== null) jump(wanted);
    wanted = null;
  });
  video.addEventListener('timeupdate', paint);
  video.addEventListener('play', () => { play.textContent = 'Pause'; big.hidden = true; wake(); track('video_play'); });
  video.addEventListener('pause', () => { play.textContent = 'Play'; wake(); });
  video.addEventListener('ended', () => { big.hidden = false; drawCue(); track('video_end'); });
  video.addEventListener('volumechange', () => {
    mute.setAttribute('aria-pressed', String(video.muted));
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
    mute: () => { video.muted = !video.muted; },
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
  };

  big.addEventListener('click', toggle);
  video.addEventListener('click', toggle);
  play.addEventListener('click', toggle);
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

  return { pause: () => video.pause() };
}

export function initShowcase(showcase: HTMLElement, track: (event: string) => void): void {
  const slides = [...showcase.querySelectorAll<HTMLElement>('[data-slide]')];
  const tabs = [...showcase.querySelectorAll<HTMLButtonElement>('[data-tab]')];
  const players = slides.map((slide) => bindPlayer(slide.querySelector<HTMLElement>('[data-player]')!, track));
  let current = 0;

  const show = (index: number, focus = false) => {
    players[current]!.pause();
    current = index;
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
