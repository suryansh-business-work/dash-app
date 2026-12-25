/**
 * For tests that click and type: a page made by jsdom, the real components loaded by Vite (already here for the
 * build), and a server that answers what the test says. Load this before anything that needs a browser.
 */
import assert from 'node:assert/strict';
// @ts-expect-error: jsdom has no types of its own, and one import does not need a package for them.
import { JSDOM } from 'jsdom';
import { createElement as h, type ComponentType, type ReactNode } from 'react';
import { createServer } from 'vite';
import { PORTAL_DIR } from '../server/config.ts';

type Module = Record<string, ComponentType<any>>;
export type Sent = { method: string; path: string; body: unknown };
/** What the server answers, by "METHOD /path"; a list is answered in turn, its last one from then on. */
export type Replies = Record<string, unknown>;

/** An answer that is not OK, with the server's message ("field: message; …" puts it at fields). */
export const refused = (message: string, status = 400) => new Response(JSON.stringify({ error: message }), { status });

const { window } = new JSDOM('<!doctype html><html lang="en"><body></body></html>', { url: 'https://app.example.com/', pretendToBeVisual: true });
const NAMES = [
  'window', 'document', 'navigator', 'location', 'localStorage', 'Node', 'Element', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLButtonElement', 'HTMLSelectElement', 'SVGElement',
  'DocumentFragment', 'MutationObserver', 'Event', 'CustomEvent', 'KeyboardEvent', 'MouseEvent', 'FocusEvent', 'InputEvent', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame', 'getSelection',
];
for (const name of NAMES) Object.defineProperty(globalThis, name, { configurable: true, writable: true, value: (window as unknown as Record<string, unknown>)[name] });
const matchMedia = (query: string) => ({ matches: false, media: query, addEventListener: () => undefined, removeEventListener: () => undefined });
class ResizeObserver { observe() {} unobserve() {} disconnect() {} }
Object.assign(window, { matchMedia, ResizeObserver, scrollTo: () => undefined });
Object.assign(globalThis, { matchMedia, ResizeObserver, IS_REACT_ACT_ENVIRONMENT: true });

export async function openBrowser() {
  const { act, cleanup, fireEvent, render, waitFor, within } = await import('@testing-library/react');
  const { MemoryRouter, useLocation } = await import('react-router-dom');
  const vite = await createServer({
    root: PORTAL_DIR, configFile: false, appType: 'custom', logLevel: 'error', cacheDir: 'node_modules/.vite-test', optimizeDeps: { noDiscovery: true },
    server: { middlewareMode: true, hmr: false, watch: null, ws: false },
  });
  const load = async (file: string) => (await vite.ssrLoadModule(file)) as Module;
  const { AuthProvider } = await load('/src/auth.tsx');
  const { DateProvider } = await load('/src/dates.tsx');
  const sent: Sent[] = [];
  let replies: Replies = {};

  globalThis.fetch = async (input, init) => {
    const call = { method: init?.method ?? 'GET', path: String(input).replace(/^\/api/, ''), body: init?.body ? (JSON.parse(String(init.body)) as unknown) : undefined };
    if (call.method !== 'GET') sent.push(call);
    const reply = replies[`${call.method} ${call.path}`];
    const answer: unknown = Array.isArray(reply) ? (reply.length > 1 ? reply.shift() : reply[0]) : reply;
    if (answer instanceof Response) return answer.clone();
    if (answer instanceof Error) throw answer;
    return answer === undefined ? refused(`No answer for ${call.method} ${call.path}`, 404) : new Response(JSON.stringify(answer));
  };

  let at = '';
  function Address() {
    const { pathname, search } = useLocation();
    at = `${pathname}${search}`;
    return null;
  }

  const page = within(document.body);
  const field = (label: string | RegExp) => page.getByLabelText(label, { selector: 'input, textarea' });
  /** The message under a field, which the field also names for people who cannot see it. */
  const messageOf = (control: Element): string => {
    const help = control.getAttribute('aria-describedby');
    return (help && document.getElementById(help)?.textContent) || '';
  };

  // Not assert.equal: what it prints of two elements is the whole page.
  const hasFocus = (element: Element) => assert.ok(document.activeElement === element, `the focus is not at ${element.outerHTML.slice(0, 120)}, but at ${document.activeElement?.outerHTML.slice(0, 120)}`);

  return {
    page, sent, waitFor, within, field, messageOf,
    /** Each label has its message under it and is marked as wrong; the first one has the focus. */
    wrong: (messages: Record<string, string>) => waitFor(() => {
      for (const [label, message] of Object.entries(messages)) {
        assert.equal(messageOf(field(label)), message, label);
        assert.equal(field(label).getAttribute('aria-invalid'), 'true', label);
      }
      hasFocus(field(Object.keys(messages)[0]!));
    }),
    hasFocus,
    /** The last thing the page sent. */
    sends: (method: string, path: string, body: unknown) => waitFor(() => assert.deepEqual(sent.at(-1), { method, path, body })),
    /** Where the address bar is. */
    address: () => at,
    // An open drawer or dialog holds its focus with a timer, which would keep the process running.
    close: () => { cleanup(); return vite.close(); },
    /** Shows one component on a clean page, with what the server answers from now on. */
    show: async (file: string, name: string, props: object = {}, { answers = {}, url = '/' }: { answers?: Replies; url?: string } = {}) => {
      cleanup();
      sent.length = 0;
      replies = { 'GET /auth/me': { user: null, db: null }, ...answers };
      const Shown = (await load(file))[name];
      assert.ok(Shown && AuthProvider && DateProvider, `${name} in ${file}`);
      const inner: ReactNode = h(MemoryRouter, { initialEntries: [url] }, h(Address), h(AuthProvider, null, h(Shown, props)));
      await act(async () => { render(h(DateProvider, null, inner)); });
    },
    answer: (next: Replies) => { replies = { ...replies, ...next }; },
    type: (label: string | RegExp, value: string) => act(async () => { fireEvent.change(field(label), { target: { value } }); }),
    /** Picks an option, by its value, of a list that is the browser's own. */
    change: (element: Element, value: string) => act(async () => { fireEvent.change(element, { target: { value } }); }),
    press: (name: string | RegExp) => act(async () => { fireEvent.click(page.getByRole('button', { name })); }),
    click: (element: Element) => act(async () => { fireEvent.click(element); }),
  };
}
export type Browser = Awaited<ReturnType<typeof openBrowser>>;
