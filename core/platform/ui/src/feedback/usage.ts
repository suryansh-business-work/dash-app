/**
 * How the portal's own pages are used, told to the portal's own server (`PortalApp usageTo`), which tells the Analytics
 * portal (engine `usage.rs`): the page opened, clicks and where, scrolling, the pointer a few times a second, that a field
 * was changed, and on each page a picture of it made of boxes. What is typed never leaves the page, and text inside
 * `data-private` is replaced by dots.
 */
import { useEffect } from 'react';
import { orgApi } from '../api.ts';
import { pagePattern, withoutPeople } from './errorReports.ts';

export type Step = { k: string; t: number } & Record<string, unknown>;
/** One element of a page's picture: where it is, what it is and its words. */
export type Box = [x: number, y: number, w: number, h: number, kind: string, label: string];

const EVERY_MS = 10_000;
const MOST = 300;
const MOST_BOXES = 200;
const MOVE_MS = 250;
const SCROLL_MS = 400;
const LOOK_MS = 1000;
const HIDDEN = '•••';
const SHOWN = 'button, a, input, select, textarea, h1, h2, h3, h4, h5, h6, label, th, td, p, li, img, [role="button"], [role="tab"], [role="menuitem"], [data-track]';

/** Words of an element that say what it is, never what was typed. */
export function labelOf(el: Element): string {
  if (el.closest('[data-private]')) return HIDDEN;
  const own = el.getAttribute('data-track') ?? el.getAttribute('aria-label');
  const field = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement;
  const words = own ?? (field ? (el.getAttribute('placeholder') ?? el.getAttribute('name') ?? '') : (el.textContent ?? ''));
  return withoutPeople(words.replace(/\s+/g, ' ').trim()).slice(0, 60);
}

export function kindOf(el: Element): string {
  const tag = el.tagName.toLowerCase();
  if (tag === 'a') return 'link';
  if (['input', 'select', 'textarea'].includes(tag)) return 'field';
  if (/^h\d$/.test(tag)) return 'heading';
  if (tag === 'img') return 'image';
  if (tag === 'button' || el.getAttribute('role')) return 'button';
  return 'text';
}

/** The page as boxes, from the top of the document: what a replay draws. */
export function picture(doc: Document = document): Box[] {
  const boxes: Box[] = [];
  for (const el of Array.from(doc.querySelectorAll(SHOWN))) {
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) continue;
    // Text that holds a box of its own is drawn by that box.
    if (kindOf(el) === 'text' && el.querySelector(SHOWN)) continue;
    boxes.push([Math.round(r.left + window.scrollX), Math.round(r.top + window.scrollY), Math.round(r.width), Math.round(r.height), kindOf(el), labelOf(el)]);
    if (boxes.length >= MOST_BOXES) break;
  }
  return boxes;
}

/** The visit of this tab: one id while it stays open. */
export function sessionId(): string {
  const kept = sessionStorage.getItem('dashapp-usage');
  if (kept) return kept;
  const made = Math.random().toString(36).slice(2, 14);
  sessionStorage.setItem('dashapp-usage', made);
  return made;
}

/** Collects steps and sends them to `path` of the open organization. */
export class Recorder {
  steps: Step[] = [];
  page = '';
  private moved = 0;
  private scrolled = 0;

  private readonly path: string;
  private readonly now: () => number;

  constructor(path: string, now: () => number = Date.now) {
    this.path = path;
    this.now = now;
  }

  add(step: Omit<Step, 't'>): void {
    this.steps.push({ ...step, t: this.now() } as Step);
    if (this.steps.length >= MOST) this.flush();
  }

  /** A new page: its address and size, then its picture once it has drawn. */
  look(): boolean {
    const page = pagePattern(window.location.pathname);
    if (page === this.page) return false;
    this.page = page;
    this.add({ k: 'view', page, title: withoutPeople(document.title).slice(0, 80), w: window.innerWidth, h: window.innerHeight });
    this.add({ k: 'frame', boxes: picture() });
    return true;
  }

  click(event: MouseEvent): void {
    const el = event.target instanceof Element ? (event.target.closest(SHOWN) ?? event.target) : null;
    this.add({ k: 'click', x: Math.round(event.pageX), y: Math.round(event.pageY), label: el ? labelOf(el) : '', kind: el ? kindOf(el) : '' });
  }

  move(event: MouseEvent): void {
    const at = this.now();
    if (at - this.moved < MOVE_MS) return;
    this.moved = at;
    this.add({ k: 'move', x: Math.round(event.pageX), y: Math.round(event.pageY) });
  }

  scroll(): void {
    const at = this.now();
    if (at - this.scrolled < SCROLL_MS) return;
    this.scrolled = at;
    this.add({ k: 'scroll', y: Math.round(window.scrollY) });
  }

  changed(event: Event): void {
    if (event.target instanceof Element) this.add({ k: 'input', label: labelOf(event.target) });
  }

  flush(): void {
    const org = /^\/o\/([^/]+)/.exec(window.location.pathname)?.[1];
    const steps = this.steps.splice(0);
    if (!org || steps.length === 0) return;
    void fetch(`${orgApi(org)}/${this.path}`, {
      method: 'POST', keepalive: true, headers: { 'content-type': 'application/json', 'x-portal-request': '1' }, body: JSON.stringify({ session: sessionId(), steps }),
    }).catch(() => undefined);
  }
}

/** Records the use of the pages while the app is open; nothing without an address. */
export function useUsage(path: string | undefined): void {
  useEffect(() => {
    if (!path) return undefined;
    const r = new Recorder(path);
    const onClick = (e: MouseEvent) => r.click(e);
    const onMove = (e: MouseEvent) => r.move(e);
    const onScroll = () => r.scroll();
    const onChange = (e: Event) => r.changed(e);
    const onHide = () => r.flush();
    const look = window.setInterval(() => r.look(), LOOK_MS);
    const send = window.setInterval(() => r.flush(), EVERY_MS);
    document.addEventListener('click', onClick, true);
    document.addEventListener('mousemove', onMove, { passive: true });
    window.addEventListener('scroll', onScroll, { passive: true });
    document.addEventListener('change', onChange, true);
    window.addEventListener('pagehide', onHide);
    return () => {
      window.clearInterval(look);
      window.clearInterval(send);
      document.removeEventListener('click', onClick, true);
      document.removeEventListener('mousemove', onMove);
      window.removeEventListener('scroll', onScroll);
      document.removeEventListener('change', onChange, true);
      window.removeEventListener('pagehide', onHide);
      r.flush();
    };
  }, [path]);
}
