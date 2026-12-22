// @ts-expect-error jsdom ships no types
import { JSDOM } from 'jsdom';
// @ts-expect-error this web app has no Node types
import { readFileSync } from 'node:fs';

/** The script websites embed (public/tracker.js), run in a browser window of its own. */
const code = readFileSync('public/tracker.js', 'utf8');
const KEY = 'pak_test';

type Sent = { url: string; key: string; credentials: string; body: { deviceId: string; userId?: string; person?: Record<string, string>; context: Record<string, string>; events: Array<Record<string, unknown>> } };
type Options = { url?: string; referrer?: string; attrs?: Record<string, string>; storage?: Record<string, string>; navigator?: Record<string, unknown>; status?: number[]; blocked?: boolean; site?: { status: number; googleTag?: string | null } | 'offline'; watch?: boolean };

function visit({ url = 'https://shop.test/offers', referrer, attrs = {}, storage = {}, navigator: nav = {}, status = [], blocked = false, site = { status: 200, googleTag: null }, watch = false }: Options = {}) {
  const sent: Sent[] = [];
  const asked: string[] = [];
  const dom = new JSDOM('<title>Offers</title><a id="go" href="https://shop.test/buy?token=1">Buy  now</a><button data-track="cta">Go</button><div data-private><button id="secret">My balance 500</button></div><p id="text">Words</p><i data-track="secret-part" data-private></i><b data-track="cta"></b><b data-track="footer"></b>', {
    url, referrer, runScripts: 'outside-only', pretendToBeVisual: true,
  });
  const w = dom.window;
  for (const [k, v] of Object.entries(storage)) w.localStorage.setItem(`dashapp.${k}`, v);
  for (const [k, v] of Object.entries(nav)) Object.defineProperty(w.navigator, k, { value: v, configurable: true });
  if (blocked) Object.defineProperty(w, 'localStorage', { get: () => { throw new Error('blocked'); } });
  w.fetch = async (to: string, init: { headers: Record<string, string>; credentials: string; body?: string }) => {
    if (!init.body) {
      asked.push(`${to} ${init.headers['x-analytics-key']}`);
      if (site === 'offline') throw new Error('offline');
      return { ok: site.status === 200, json: async () => ({ googleTag: site.googleTag }) };
    }
    sent.push({ url: to, key: init.headers['x-analytics-key']!, credentials: init.credentials, body: JSON.parse(init.body) as Sent['body'] });
    const next = status.shift() ?? 202;
    if (next === 0) throw new Error('offline');
    return { status: next };
  };
  let hidden = false;
  Object.defineProperty(w.document, 'visibilityState', { get: () => (hidden ? 'hidden' : 'visible') });
  const own: Record<string, string> = { 'data-key': KEY, ...attrs };
  Object.defineProperty(w.document, 'currentScript', { get: () => ({ src: 'https://analytics.test/tracker.js', getAttribute: (k: string) => own[k] ?? null }) });
  // A browser tells which elements are in view; jsdom has none, so a test says it.
  type Watcher = { call: (entries: Array<{ target: unknown; intersectionRatio: number }>) => void; watched: unknown[]; ended: boolean };
  const watchers: Watcher[] = [];
  if (watch) {
    w.IntersectionObserver = class {
      self: Watcher;
      constructor(call: Watcher['call']) { this.self = { call, watched: [], ended: false }; watchers.push(this.self); }
      observe(el: unknown) { this.self.watched.push(el); }
      disconnect() { this.self.ended = true; }
    };
  }
  w.eval(code);
  const settle = async (ms = 5100) => { await new Promise((r) => { w.setTimeout(r, ms); }); };
  return {
    w, sent, asked, settle, watchers,
    inView: (el: unknown, intersectionRatio: number) => { watchers.at(-1)!.call([{ target: el, intersectionRatio }]); },
    tags: () => [...w.document.querySelectorAll('script[src]')].map((s: { src: string }) => s.src) as string[],
    /** How large the page is, in pixels; the window is 1024 by 768. */
    size: (width: number, height: number) => {
      Object.defineProperty(w.document.documentElement, 'scrollWidth', { value: width, configurable: true });
      Object.defineProperty(w.document.documentElement, 'scrollHeight', { value: height, configurable: true });
    },
    scrollTo: (top: number) => { w.scrollY = top; w.dispatchEvent(new w.Event('scroll')); },
    stored: (k: string) => w.localStorage.getItem(`dashapp.${k}`) as string | null,
    events: () => sent.flatMap((s) => s.body.events),
    names: () => sent.flatMap((s) => s.body.events.map((e) => e.eventName)),
    show: (next: boolean) => { hidden = !next; w.document.dispatchEvent(new w.Event('visibilitychange')); },
  };
}

/** Sends what is waiting at once, as leaving the page does. */
const leave = async (v: ReturnType<typeof visit>) => {
  v.w.dispatchEvent(new v.w.Event('pagehide'));
  await new Promise((r) => { setTimeout(r, 0); });
};

describe('tracker.js', () => {
  it('sends the first page with where the visit came from', async () => {
    const v = visit({ url: 'https://shop.test/offers?utm_source=insta&utm_campaign=Diwali&email=a@b.co', referrer: 'https://l.instagram.com/' });
    await leave(v);
    expect(v.sent).toHaveLength(1);
    const { url, key, credentials, body } = v.sent[0]!;
    expect([url, key, credentials]).toEqual(['https://analytics.test/api/analytics/ingest', KEY, 'omit']);
    expect(body.context).toMatchObject({ utmSource: 'insta', utmCampaign: 'Diwali', referrer: 'https://l.instagram.com/', landingPath: '/offers', language: 'en-US' });
    expect(body.events[0]).toMatchObject({ eventName: 'screen_view', screenName: '/offers', path: '/offers', title: 'Offers', platform: 'web', sessionId: expect.any(String) });
    expect(JSON.stringify(body)).not.toContain('a@b.co');
    expect(v.w.document.cookie).toBe('');
  });

  it('knows an ad by its click id and ignores its own site as a referrer', async () => {
    const ad = visit({ url: 'https://shop.test/?gclid=1' });
    await leave(ad);
    expect(ad.sent[0]!.body.context).toMatchObject({ utmSource: 'google', utmMedium: 'cpc' });
    const bing = visit({ url: 'https://shop.test/?msclkid=1', referrer: 'https://shop.test/a' });
    await leave(bing);
    expect(bing.sent[0]!.body.context).toMatchObject({ utmSource: 'bing', utmMedium: 'cpc' });
    expect(bing.sent[0]!.body.context.referrer).toBeUndefined();
  });

  it('keeps one visit for half an hour and starts another for a new campaign', async () => {
    const session = (minutes: number, context = {}) => JSON.stringify({ id: 's-old', at: Date.now() - minutes * 60_000, context });
    const ids = async (o: Options) => { const v = visit(o); await leave(v); return { session: v.events()[0]!.sessionId, device: v.sent[0]!.body.deviceId }; };
    expect(await ids({ storage: { visitor: 'v-1', session: session(20) } })).toEqual({ session: 's-old', device: 'v-1' });
    const late = await ids({ storage: { visitor: 'v-1', session: session(31) } });
    expect(late.device).toBe('v-1');
    expect(late.session).not.toBe('s-old');
    expect((await ids({ url: 'https://shop.test/?utm_source=mail', storage: { session: session(5) } })).session).not.toBe('s-old');
    expect((await ids({ url: 'https://shop.test/?utm_source=mail', storage: { session: session(5, { utmSource: 'mail' }) } })).session).toBe('s-old');
    expect((await ids({ storage: { session: 'not json' } })).session).toEqual(expect.any(String));
  });

  it('follows a single-page app and times each page', async () => {
    const v = visit();
    await v.settle(30);
    v.w.history.pushState({}, '', '/cart?step=1');
    v.w.history.replaceState({}, '', '/cart?step=2');
    await v.settle(30);
    v.show(false);
    v.show(true);
    await leave(v);
    const views = v.events().filter((e) => e.eventName === 'screen_view');
    expect(views.map((e) => e.screenName)).toEqual(['/offers', '/cart']);
    expect(views[1]).toMatchObject({ previousScreen: '/offers', durationMs: expect.any(Number) });
    expect(views[1]!.durationMs as number).toBeGreaterThan(20);
    expect(v.events().find((e) => e.eventName === 'app_background')).toMatchObject({ screenName: '/cart', durationMs: expect.any(Number) });
  });

  it('sends clicks, rage clicks and errors, and nothing private', async () => {
    const v = visit();
    const click = (id: string) => v.w.document.querySelector(id).dispatchEvent(new v.w.MouseEvent('click', { bubbles: true }));
    click('#go');
    click('#text');
    click('#secret');
    for (let i = 0; i < 4; i += 1) click('[data-track]');
    v.w.dispatchEvent(new v.w.ErrorEvent('error', { error: new TypeError('card 4111'), filename: 'https://shop.test/app.js?v=1', lineno: 7 }));
    v.w.dispatchEvent(new v.w.Event('error'));
    await leave(v);
    expect(v.events()[1]).toMatchObject({ eventName: 'element_click', elementId: 'go', elementName: 'Buy now', elementType: 'a', targetHref: 'https://shop.test/buy' });
    expect(v.names().filter((n) => n === 'element_click')).toHaveLength(5);
    expect(v.names().filter((n) => n === 'rage_click')).toHaveLength(1);
    expect(v.events().filter((e) => e.eventName === 'render_error')).toEqual([expect.objectContaining({ properties: { error_name: 'TypeError', where: 'app.js:7' } })]);
    expect(JSON.stringify(v.sent)).not.toMatch(/balance|4111/);
  });

  it('names people and takes events of the website\'s own', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const v = visit();
    v.w.console.warn = warn;
    v.w.dashapp.identify('u-1');
    v.w.dashapp.track('purchase', { value: 499 });
    v.w.dashapp.track('Bad Name');
    await leave(v);
    await leave(v);
    // Before and after signing in are two batches: the first names nobody.
    expect(v.sent.map((s) => [s.body.userId, s.body.events.length])).toEqual([[undefined, 1], ['u-1', 1]]);
    expect(v.sent[1]!.body.events[0]).toMatchObject({ eventName: 'purchase', properties: { value: 499 } });
    expect(warn).toHaveBeenCalledOnce();
    const before = v.stored('visitor');
    v.w.dashapp.reset();
    expect([v.stored('user'), v.stored('visitor')]).toEqual([null, null]);
    v.w.dashapp.track('search_performed');
    expect(v.stored('visitor')).not.toBe(before);
  });

  it('tells where a page is clicked and how far it was seen', async () => {
    const v = visit({ attrs: { 'data-version': '2.1.0' } });
    const click = (x: number, y: number) => v.w.document.querySelector('#go').dispatchEvent(new v.w.MouseEvent('click', { bubbles: true, clientX: x, clientY: y }));
    click(10, 10);
    v.size(1024, 3072);
    v.scrollTo(1536);
    click(512, 384);
    v.scrollTo(0);
    click(0, 0);
    v.w.history.pushState({}, '', '/cart');
    await v.settle(30);
    v.show(false);
    await leave(v);
    const clicks = v.events().filter((e) => e.eventName === 'element_click');
    // Before the page has a size, and by keyboard, a click has no place.
    expect(clicks.map((e) => e.properties)).toEqual([undefined, { click_x: 50, click_y: 62.5 }, undefined]);
    const opened = v.events().find((e) => e.previousScreen === '/offers')!;
    expect(opened).toMatchObject({ screenName: '/cart', properties: { scroll_depth: 75 }, appVersion: '2.1.0' });
    expect(v.events().find((e) => e.eventName === 'app_background')).toMatchObject({ screenName: '/cart', properties: { scroll_depth: 25 } });
  });

  it('tells the name of who signed in once, and forgets it with them', async () => {
    const v = visit({ status: [202, 503] });
    v.w.dashapp.identify('u-1', { name: ' Asha Rao ', email: 'asha@acme.com', phone: 9199, city: 'Delhi' });
    v.w.dashapp.track('sign_in');
    await leave(v);
    await leave(v);
    await leave(v);
    v.w.dashapp.track('purchase');
    await leave(v);
    const who = { name: 'Asha Rao', email: 'asha@acme.com', phone: '9199' };
    // The page view before signing in, the batch that failed, the same again, and the one after it.
    expect(v.sent.map((s) => s.body.person)).toEqual([undefined, who, who, undefined]);
    v.w.dashapp.identify('u-2', {});
    expect([v.stored('user'), v.stored('person')]).toEqual(['u-2', null]);
    v.w.dashapp.identify('');
    expect(v.stored('user')).toBe('u-2');
    v.w.dashapp.reset();
    expect(v.stored('user')).toBeNull();
  });

  it('loads the Google tag of the website, for those who may be tracked', async () => {
    const asks = { attrs: { 'data-consent': 'required' }, site: { status: 200, googleTag: 'G-AB12CD34' } };
    const v = visit(asks);
    await v.settle(20);
    expect([v.asked, v.tags()]).toEqual([[], []]);
    v.w.dashapp.consent(true);
    await v.settle(20);
    expect(v.asked).toEqual([`https://analytics.test/api/analytics/site ${KEY}`]);
    expect(v.tags()).toEqual(['https://www.googletagmanager.com/gtag/js?id=G-AB12CD34']);
    expect([...v.w.dataLayer[1]]).toEqual(['config', 'G-AB12CD34']);
    // Taken back and given again: switched off, then on, and loaded once.
    v.w.dashapp.consent(false);
    expect([v.w['ga-disable-G-AB12CD34'], v.stored('site')]).toEqual([true, null]);
    v.w.dashapp.consent(true);
    await v.settle(20);
    expect([v.w['ga-disable-G-AB12CD34'], v.tags().length]).toEqual([false, 1]);
  });

  it('asks for the Google tag once an hour, and goes on without it', async () => {
    const site = (minutes: number) => JSON.stringify({ at: Date.now() - minutes * 60_000, tag: 'G-OLD123' });
    const fresh = visit({ storage: { site: site(10) } });
    await fresh.settle(20);
    expect([fresh.asked.length, fresh.tags().length]).toEqual([0, 1]);
    const late = visit({ storage: { site: site(61) } });
    await late.settle(20);
    expect([late.asked.length, late.tags().length]).toEqual([1, 0]);
    for (const answer of ['offline', { status: 401 }, { status: 200, googleTag: '"><script>' }] as const) {
      const v = visit({ site: answer, storage: { site: 'not json' } });
      await v.settle(20);
      expect(v.tags()).toEqual([]);
      await leave(v);
      expect(v.names()).toEqual(['screen_view']);
    }
    const left = visit({ site: { status: 200, googleTag: 'G-AB12CD34' } });
    left.w.dashapp.consent(false);
    await left.settle(20);
    expect([left.stored('site'), left.tags()]).toEqual([null, []]);
  });

  it('never tracks someone who asked not to be', async () => {
    for (const navigator of [{ doNotTrack: '1' }, { globalPrivacyControl: true }]) {
      const v = visit({ navigator });
      v.w.dashapp.identify('u-1');
      v.w.dashapp.consent(true);
      await leave(v);
      expect(v.sent).toEqual([]);
      expect([v.stored('visitor'), v.stored('user')]).toEqual([null, null]);
    }
  });

  it('waits for consent, and forgets when it is taken back', async () => {
    const v = visit({ attrs: { 'data-consent': 'required' } });
    await leave(v);
    expect([v.sent.length, v.stored('visitor')]).toEqual([0, null]);
    v.w.dashapp.consent(true);
    await leave(v);
    expect(v.names()).toEqual(['screen_view']);
    expect(v.stored('visitor')).not.toBeNull();
    v.w.dashapp.consent(false);
    v.w.dashapp.track('purchase');
    await leave(v);
    expect([v.sent.length, v.stored('visitor')]).toEqual([1, null]);
    const asked = visit({ storage: { consent: 'no' } });
    await leave(asked);
    expect(asked.sent).toEqual([]);
  });

  it('keeps events through a failure and drops them when they are refused', async () => {
    const v = visit({ status: [0, 503, 422] });
    await leave(v);
    await leave(v);
    await leave(v);
    expect(v.events().map((e) => e.clientEventId)).toEqual(Array(3).fill(v.events()[0]!.clientEventId));
    await leave(v);
    expect(v.sent).toHaveLength(3);
  });

  it('tells when somebody installs the website as an app', async () => {
    const v = visit();
    v.w.dispatchEvent(new v.w.Event('appinstalled'));
    await leave(v);
    expect(v.names()).toEqual(['screen_view', 'app_install']);
  });

  it('tells how long a named part of a page was in view and where it lies', async () => {
    const v = visit({ watch: true });
    await v.settle(450);
    const first = v.watchers[0]!;
    // Only named parts, none of them private, each name once.
    expect(first.watched.map((el) => (el as Element).getAttribute('data-track'))).toEqual(['cta', 'footer']);
    const [cta, footer] = first.watched as HTMLElement[];
    v.size(1000, 3000);
    cta!.getBoundingClientRect = () => ({ left: 100, top: 300, width: 200, height: 100 }) as DOMRect;
    footer!.getBoundingClientRect = () => ({ left: 0, top: 0, width: 0, height: 0 }) as DOMRect;
    // A part half in view counts; a flyby of less than half a second does not.
    v.inView(cta, 0.6);
    v.inView(footer, 1);
    v.inView(footer, 0.1);
    await v.settle(600);
    v.inView(cta, 0.2);
    v.inView(cta, 0.7);
    await v.settle(30);
    // Leaving for another page tells what the first one showed, then the next page is watched again.
    v.w.history.pushState({}, '', '/cart');
    await v.settle(450);
    await leave(v);
    const seen = v.events().filter((e) => e.eventName === 'component_view');
    expect(seen).toHaveLength(1);
    expect(seen[0]).toMatchObject({ elementId: 'cta', screenName: '/offers', properties: { box_x: 10, box_y: 10, box_w: 20, box_h: 3.3, page_w: 1000, page_h: 3000 } });
    expect((seen[0]!.properties as { exposure_ms: number }).exposure_ms).toBeGreaterThanOrEqual(600);
    expect(first.ended && v.watchers).toHaveLength(2);
    // While the tab is hidden nothing is counted, and what was seen is told once; coming back counts again.
    v.inView(v.watchers[1]!.watched[0], 1);
    v.inView(v.watchers[1]!.watched[1], 1);
    await v.settle(600);
    v.show(false);
    v.show(true);
    await v.settle(600);
    v.show(false);
    await leave(v);
    const again = v.events().filter((e) => e.eventName === 'component_view');
    expect(again.map((e) => [e.screenName, e.elementId])).toEqual([['/offers', 'cta'], ['/cart', 'cta'], ['/cart', 'footer'], ['/cart', 'cta'], ['/cart', 'footer']]);
    // A part with no size is told without its place.
    expect(again[2]!.properties).toEqual({ exposure_ms: expect.any(Number), page_w: 1000, page_h: 3000 });
  }, 12_000);

  it('sends by itself after a few seconds and in batches', async () => {
    const v = visit({ attrs: { 'data-endpoint': 'https://own.test/in' } });
    for (let i = 0; i < 25; i += 1) v.w.dashapp.track('scroll');
    await v.settle();
    expect(v.sent.map((s) => s.body.events.length)).toEqual([20, 6]);
    expect(v.sent[0]!.url).toBe('https://own.test/in');
  }, 10_000);

  it('works in a browser that stores nothing, and does nothing without a key or twice', async () => {
    const v = visit({ blocked: true, navigator: { userAgent: 'Mozilla/5.0 (iPhone) Mobi' } });
    v.w.dashapp.track('purchase');
    await leave(v);
    expect(v.names()).toEqual(['screen_view', 'purchase']);
    expect(v.events()[0]).toMatchObject({ platform: 'mweb', sessionId: v.events()[1]!.sessionId });
    const api = v.w.dashapp;
    v.w.eval(code);
    expect(v.w.dashapp).toBe(api);
    expect(visit({ attrs: { 'data-key': '' } }).w.dashapp).toBeUndefined();
  });
});
