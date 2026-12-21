// The transcript drawer beside the home films: one panel for the slider, filled from the shown film's captions track.
// It is not modal, so the film stays usable while it is read.
import { activeLine, formatTime } from '../scripts/player';

export type Film = { video: HTMLVideoElement; name: string; srt: string };
export type Transcript = {
  toggle: (film: Film) => void;
  close: () => void;
  /** Another film is shown: an open drawer changes with it. */
  follow: (film: Film) => void;
};

export function createTranscript(showcase: HTMLElement): Transcript {
  const q = <T extends HTMLElement>(selector: string) => showcase.querySelector<T>(selector)!;
  const panel = q('[data-transcript]');
  const list = q('[data-transcript-list]');
  const empty = q('[data-transcript-empty]');
  const name = q('[data-transcript-film]');
  const srt = q<HTMLAnchorElement>('[data-transcript-srt]');
  const closeButton = q<HTMLButtonElement>('[data-transcript-close]');
  let stop = () => {};

  const expanded = (open: boolean) =>
    showcase.querySelectorAll('[data-transcript-toggle]').forEach((button) => button.setAttribute('aria-expanded', String(open)));

  const show = ({ video, name: title, srt: href }: Film) => {
    stop();
    name.textContent = title;
    srt.href = href;
    let starts: number[] = [];
    let current = -1;
    const mark = () => {
      const next = activeLine(starts, video.currentTime);
      if (next === current) return;
      list.children[current]?.firstElementChild?.removeAttribute('aria-current');
      current = next;
      const line = list.children[current];
      if (!(line instanceof HTMLElement)) return;
      line.firstElementChild!.setAttribute('aria-current', 'true');
      // Scroll the list only, never the page.
      list.scrollTop = line.offsetTop - list.clientHeight / 3;
    };
    const render = () => {
      const cues = Array.from(video.textTracks[0]?.cues ?? []) as VTTCue[];
      starts = cues.map((cue) => cue.startTime);
      current = -1;
      empty.hidden = cues.length > 0;
      list.replaceChildren(...cues.map((cue) => {
        const item = document.createElement('li');
        const line = document.createElement('button');
        line.type = 'button';
        line.className = 'transcript__line';
        const time = document.createElement('span');
        time.className = 'transcript__time';
        time.textContent = formatTime(cue.startTime);
        const text = document.createElement('span');
        text.textContent = cue.text.replaceAll('\n', ' ');
        line.append(time, text);
        line.addEventListener('click', () => {
          video.currentTime = cue.startTime;
          void video.play().catch(() => {});
          mark();
        });
        item.append(line);
        return item;
      }));
      mark();
    };
    const track = video.querySelector('track');
    track?.addEventListener('load', render);
    video.addEventListener('timeupdate', mark);
    stop = () => {
      track?.removeEventListener('load', render);
      video.removeEventListener('timeupdate', mark);
    };
    render();
  };

  const close = () => {
    if (panel.hidden) return;
    const hadFocus = panel.contains(document.activeElement);
    panel.hidden = true;
    showcase.classList.remove('has-transcript');
    expanded(false);
    stop();
    // Back to the button that opens it, on the film that is showing now.
    if (hadFocus) q('[data-slide].is-active [data-transcript-toggle]').focus({ preventScroll: true });
  };

  const open = (film: Film) => {
    showcase.classList.add('has-transcript');
    panel.hidden = false;
    expanded(true);
    show(film);
    closeButton.focus({ preventScroll: true });
    // On a narrow screen the drawer takes the lower half, so the film moves to the top.
    if (globalThis.matchMedia('(max-width: 64rem)').matches) film.video.closest('[data-slide]')?.scrollIntoView({ block: 'start' });
  };

  closeButton.addEventListener('click', close);
  showcase.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') close();
  });

  return {
    toggle: (film) => (panel.hidden ? open(film) : close()),
    close,
    follow: (film) => {
      if (!panel.hidden) show(film);
    },
  };
}
