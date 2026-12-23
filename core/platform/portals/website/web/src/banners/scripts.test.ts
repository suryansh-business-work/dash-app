import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import bannerScript from '../../../server/src/banners.js?raw';
import consentScript from '../../../server/src/consent.js?raw';

/** Both scripts run on the organization's own pages: these tests load them into one and look at what a visitor gets. */

const API = 'https://portal.example.com/api/public/o/acme';
const ALLOWED = 'cms_consent=v1.a1.m0.abcdef123456; path=/';
let sent: Array<{ url: string; body: Record<string, unknown> }> = [];
let watchers: Array<(entries: Array<{ isIntersecting: boolean; target: Element }>) => void> = [];

const run = (source: string) => new Function(source)();
const forget = () => document.cookie.split(';').map((c) => c.trim().split('=')[0]!).filter(Boolean).forEach((n) => { document.cookie = `${n}=; path=/; max-age=0`; });
const events = () => sent.map((s) => s.body['event']);

beforeEach(() => {
  sent = [];
  watchers = [];
  forget();
  localStorage.clear();
  document.body.innerHTML = '';
  vi.stubGlobal('fetch', vi.fn((url: string, init: RequestInit) => {
    sent.push({ url, body: JSON.parse(init.body as string) as Record<string, unknown> });
    return Promise.resolve(Response.json({ ok: true }));
  }));
  Object.defineProperty(navigator, 'sendBeacon', {
    configurable: true,
    value: vi.fn((url: string, blob: Blob) => { void blob.text().then((t) => sent.push({ url, body: JSON.parse(t) as Record<string, unknown> })); return true; }),
  });
});
afterEach(() => { vi.unstubAllGlobals(); });

describe('banner counts', () => {
  const strip = (id = 'TS-AB12CD') => {
    document.body.innerHTML = `<div data-cms-banner="${id}" data-cms-api="${API}"><a data-cms-link href="/join">Join</a><a data-cms-terms href="/terms">T&C</a><button data-cms-close>x</button><p>words</p></div>`;
    return document.querySelector<HTMLElement>('[data-cms-banner]')!;
  };
  const watching = () => vi.stubGlobal('IntersectionObserver', class {
    constructor(cb: (typeof watchers)[number]) { watchers.push(cb); }
    observe() {}
    unobserve() {}
  });
  const seen = (box: Element) => watchers[0]!([{ isIntersecting: true, target: box }]);
  const settle = () => new Promise((r) => setTimeout(r, 20));

  it('does nothing on a page without a banner', () => {
    document.body.innerHTML = '<p>No banner</p>';
    run(bannerScript);
    expect(sent).toEqual([]);
  });

  it('counts nothing until the visitor allowed analytics', async () => {
    watching();
    const box = strip();
    run(bannerScript);
    seen(box);
    box.querySelector<HTMLElement>('a')!.click();
    await settle();
    expect(sent).toEqual([]);
    // Then the visitor allows it: the banner that was seen is counted once.
    document.cookie = ALLOWED;
    document.dispatchEvent(new CustomEvent('cms-consent'));
    await settle();
    expect(events()).toEqual(['impression']);
    document.dispatchEvent(new CustomEvent('cms-consent'));
    await settle();
    expect(events()).toEqual(['impression']);
    expect(sent[0]!.url).toBe(`${API}/banners/TS-AB12CD/count`);
    expect(sent[0]!.body).toEqual({ event: 'impression', analytics: true });
  });

  it('counts a banner when it is seen, and each click, link, terms link and close', async () => {
    document.cookie = ALLOWED;
    watching();
    const box = strip();
    run(bannerScript);
    watchers[0]!([{ isIntersecting: false, target: box }]);
    await settle();
    expect(sent).toEqual([]);
    seen(box);
    box.querySelector<HTMLElement>('p')!.click();
    box.querySelector<HTMLElement>('a[data-cms-link]')!.addEventListener('click', (e) => e.preventDefault());
    box.querySelector<HTMLElement>('a[data-cms-link]')!.click();
    box.querySelector<HTMLElement>('a[data-cms-terms]')!.addEventListener('click', (e) => e.preventDefault());
    box.querySelector<HTMLElement>('a[data-cms-terms]')!.click();
    await settle();
    expect(events()).toEqual(['impression', 'click', 'click', 'link', 'click', 'terms']);
  });

  it('closes a banner for a day and counts the close', async () => {
    document.cookie = ALLOWED;
    watching();
    const box = strip();
    run(bannerScript);
    box.querySelector<HTMLElement>('button')!.click();
    await settle();
    expect(events()).toEqual(['close']);
    expect(box.hidden).toBe(true);
    const until = (JSON.parse(localStorage.getItem('cms_closed')!) as Record<string, number>)['TS-AB12CD']!;
    expect(until - Date.now()).toBeGreaterThan(23 * 3_600_000);
    // On the next page it stays away and is not counted as seen.
    sent = [];
    watchers = [];
    const again = strip();
    run(bannerScript);
    expect(again.hidden).toBe(true);
    expect(watchers[0]).toBeDefined();
    await settle();
    expect(sent).toEqual([]);
  });

  it('shows a banner again once its day is over, and copes with broken storage', async () => {
    localStorage.setItem('cms_closed', JSON.stringify({ 'TS-AB12CD': Date.now() - 1000 }));
    const box = strip();
    run(bannerScript);
    expect(box.hidden).toBe(false);
    localStorage.setItem('cms_closed', '{not json');
    const other = strip('TS-OTHER1');
    run(bannerScript);
    expect(other.hidden).toBe(false);
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('Private mode'); });
    other.querySelector<HTMLElement>('button')!.click();
    expect(other.hidden).toBe(true);
    vi.restoreAllMocks();
  });

  it('counts at once when the browser cannot tell what is on screen, and falls back to fetch', async () => {
    document.cookie = ALLOWED;
    Object.defineProperty(navigator, 'sendBeacon', { configurable: true, value: vi.fn(() => false) });
    strip();
    run(bannerScript);
    await settle();
    expect(events()).toEqual(['impression']);
    expect(fetch).toHaveBeenCalledTimes(1);
    Object.defineProperty(navigator, 'sendBeacon', { configurable: true, value: vi.fn(() => { throw new Error('No'); }) });
    document.querySelector<HTMLElement>('p')!.click();
    await settle();
    expect(events()).toEqual(['impression', 'click']);
    vi.stubGlobal('fetch', vi.fn(() => { throw new Error('Offline'); }));
    expect(() => document.querySelector<HTMLElement>('p')!.click()).not.toThrow();
    Object.defineProperty(navigator, 'sendBeacon', { configurable: true, value: undefined });
  });

  it('does not count a visitor whose cookie is not an allowing one', async () => {
    for (const cookie of ['cms_consent=v1.a0.m1.abcdef123456', 'cms_consent=nonsense']) {
      forget();
      document.cookie = `${cookie}; path=/`;
      sent = [];
      strip();
        run(bannerScript);
      await settle();
      expect(sent).toEqual([]);
    }
  });
});

describe('the cookie box', () => {
  const page = (attributes = '') => {
    document.body.innerHTML = `<main>Hi</main>
      <script type="text/plain" data-consent="analytics" src="https://stats.example.com/a.js" async></script>
      <script type="text/plain" data-consent="marketing">window.marketingOn = true;</script>
      <div class="cms-privacy" data-cms-consent="main" data-cms-api="${API}" data-cms-policy="/privacy" data-cms-domain="" data-cms-message="${attributes}"><button type="button" data-consent-open>Privacy choices</button></div>`;
  };
  const panel = () => document.querySelector<HTMLElement>('section.cms-consent')!;
  const press = (name: string) => [...panel().querySelectorAll('button')].find((b) => b.textContent === name)!.click();
  const started = () => [...document.querySelectorAll('script')].filter((s) => !s.getAttribute('type') && s.getAttribute('data-started') === null);
  const settle = () => new Promise((r) => setTimeout(r, 10));
  const cookie = () => document.cookie.match(/cms_consent=([^;]*)/)?.[1];

  it('does nothing on a page of a site that does not ask', () => {
    document.body.innerHTML = '<main>Hi</main>';
    run(consentScript);
    expect(panel()).toBeNull();
  });

  it('asks first, with both answers as plain as each other and nothing allowed yet', () => {
    page('We use &quot;cookies&quot;');
    run(consentScript);
    expect(panel().hidden).toBe(false);
    expect(panel().getAttribute('role')).toBe('dialog');
    expect(panel().textContent).toContain('We use "cookies"');
    expect(panel().querySelector<HTMLAnchorElement>('a')!.getAttribute('href')).toBe('/privacy');
    const main = [...panel().querySelectorAll('.cms-consent-main')].map((b) => b.textContent);
    expect(main).toEqual(['Accept all', 'Reject all']);
    expect(panel().querySelector('fieldset')!.hidden).toBe(true);
    expect(cookie()).toBeUndefined();
    expect(started()).toHaveLength(0);
  });

  it('says it in its own words when none were given', () => {
    page();
    document.querySelector('[data-cms-consent]')!.removeAttribute('data-cms-message');
    document.querySelector('[data-cms-consent]')!.removeAttribute('data-cms-policy');
    run(consentScript);
    expect(panel().textContent).toContain('We use cookies to keep the site working');
    expect(panel().querySelector('a')).toBeNull();
  });

  it('accepts all: keeps the choice, tells the site, and starts the scripts that waited', async () => {
    page();
    const heard = vi.fn();
    document.addEventListener('cms-consent', heard);
    run(consentScript);
    press('Accept all');
    await settle();
    expect(cookie()).toMatch(/^v1\.a1\.m1\.[0-9a-f]{24}$/);
    expect(panel().hidden).toBe(true);
    expect(heard).toHaveBeenCalledTimes(1);
    const body = (fetch as unknown as { mock: { calls: Array<[string, RequestInit]> } }).mock.calls[0]!;
    expect(body[0]).toBe(`${API}/consent`);
    expect(JSON.parse(body[1].body as string)).toEqual({ site: 'main', id: cookie()!.split('.')[3], choice: 'accept-all', analytics: true, marketing: true });
    const live = started();
    expect(live).toHaveLength(2);
    expect(live[0]!.getAttribute('src')).toBe('https://stats.example.com/a.js');
    expect(live[1]!.text).toContain('marketingOn');
    document.removeEventListener('cms-consent', heard);
  });

  it('rejects all: nothing optional starts and the analytics cookies are removed', async () => {
    page();
    document.cookie = '_ga=GA1.2.3; path=/';
    document.cookie = '_fbp=fb.1; path=/';
    run(consentScript);
    press('Reject all');
    await settle();
    expect(cookie()).toMatch(/^v1\.a0\.m0\./);
    expect(document.cookie).not.toContain('_ga');
    expect(document.cookie).not.toContain('_fbp');
    expect(started()).toHaveLength(0);
    const sentBody = JSON.parse(((fetch as unknown as { mock: { calls: Array<[string, RequestInit]> } }).mock.calls[0]![1]).body as string) as Record<string, unknown>;
    expect(sentBody).toMatchObject({ choice: 'reject-all', analytics: false, marketing: false });
  });

  it('lets the visitor choose each box, which start unticked', async () => {
    page();
    run(consentScript);
    const fieldset = panel().querySelector('fieldset')!;
    press('Customise');
    expect(fieldset.hidden).toBe(false);
    const [analytics, marketing] = [...fieldset.querySelectorAll<HTMLInputElement>('input:not([disabled])')];
    expect([analytics!.checked, marketing!.checked]).toEqual([false, false]);
    expect(fieldset.querySelector<HTMLInputElement>('input[disabled]')!.checked).toBe(true);
    analytics!.click();
    press('Save my choices');
    await settle();
    expect(cookie()).toMatch(/^v1\.a1\.m0\./);
    expect(started()).toHaveLength(1);
    expect(JSON.parse(((fetch as unknown as { mock: { calls: Array<[string, RequestInit]> } }).mock.calls[0]![1]).body as string)).toMatchObject({ choice: 'custom', analytics: true, marketing: false });
  });

  it('stays quiet for a visitor who chose, starts what they allowed, and opens again from the footer link', () => {
    page();
    document.cookie = 'cms_consent=v1.a1.m0.abcdef123456; path=/';
    run(consentScript);
    expect(panel().hidden).toBe(true);
    expect(started()).toHaveLength(1);
    const opener = document.querySelector<HTMLElement>('[data-consent-open]')!;
    opener.click();
    expect(panel().hidden).toBe(false);
    const [analytics, marketing] = [...panel().querySelectorAll<HTMLInputElement>('input:not([disabled])')];
    expect([analytics!.checked, marketing!.checked]).toEqual([true, false]);
    // A click elsewhere is left alone.
    panel().hidden = true;
    document.querySelector<HTMLElement>('main')!.click();
    expect(panel().hidden).toBe(true);
    document.dispatchEvent(new Event('click'));
    expect(panel().hidden).toBe(true);
  });

  it('asks again when the cookie is not one of its own', () => {
    for (const bad of ['nonsense', 'v2.a1.m1.abcdef123456', 'v1.a1.m1.SHORT']) {
      forget();
      document.cookie = `cms_consent=${bad}; path=/`;
      page();
      run(consentScript);
      expect(panel().hidden).toBe(false);
    }
  });

  it('starts the page again when something allowed is withdrawn, because a script that ran cannot be taken back', async () => {
    page();
    document.cookie = 'cms_consent=v1.a1.m1.abcdef123456; path=/';
    const reload = vi.fn();
    vi.stubGlobal('location', { hostname: 'localhost', protocol: 'https:', reload });
    run(consentScript);
    document.querySelector<HTMLElement>('[data-consent-open]')!.click();
    press('Reject all');
    await settle();
    expect(reload).toHaveBeenCalledTimes(1);
    expect(cookie()).toMatch(/^v1\.a0\.m0\.abcdef123456$/);
  });

  it('shares its cookie with the subdomains of the domain it was told', () => {
    page();
    document.querySelector('[data-cms-consent]')!.setAttribute('data-cms-domain', '.acme.com');
    vi.stubGlobal('location', { hostname: 'shop.acme.com', protocol: 'http:', reload: vi.fn() });
    const writes: string[] = [];
    const set = vi.spyOn(document, 'cookie', 'set').mockImplementation((v) => { writes.push(v); });
    run(consentScript);
    press('Accept all');
    set.mockRestore();
    expect(writes.find((w) => w.startsWith('cms_consent='))).toContain('Domain=.acme.com');
    expect(writes.find((w) => w.startsWith('cms_consent='))).not.toContain('Secure');
    document.querySelector('[data-cms-consent]')!.setAttribute('data-cms-domain', 'other.org');
  });
});
