import { afterEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse, session } from '../test/fixtures.ts';
import { groupsOf, marked, forgetSearches, recentSearches, rememberSearch } from './results.ts';
import {
  keywords, pageHref, pickSources, portalRows, portalsToAsk, rowsOf, searchAll, searchParams, sourceOf,
  type PortalAnswer, type PortalState, type RecordHit,
} from './searchApi.ts';

const acme = session.orgs[0]!;
const [crm, hr, finance] = session.apps;

const hit = (over: Partial<RecordHit> = {}): RecordHit => ({
  module: 'leads', moduleName: 'Leads', singular: 'Lead', id: 'l1', title: 'Cafe Blue', matches: [{ field: 'city', label: 'City', text: 'Lucknow' }],
  facts: ['City: Lucknow', 'Status: Hot'], score: 90, updatedAt: '2026-12-01T00:00:00Z', section: 'leads', via: null, ...over,
});
const answer = (id: string, name: string, records: RecordHit[], pages: PortalAnswer['pages'] = []): PortalAnswer => ({ portal: { id, name }, query: 'blue', pages, records, modules: [], truncated: false });

afterEach(() => { vi.unstubAllGlobals(); window.localStorage.clear(); });

describe('keywords', () => {
  it('drops filler in English and Hindi, short words and repeats, and keeps emails and numbers', () => {
    expect(keywords('Which leads are in Lucknow and kaun sa Lucknow wala')).toEqual(['leads', 'lucknow', 'sa']);
    expect(keywords('mail asha@acme.com about order 4521!')).toEqual(['mail', 'asha@acme.com', 'order', '4521']);
    expect(keywords('a I of')).toEqual([]);
    expect(keywords('one two three four five six seven eight')).toHaveLength(6);
  });
});

describe('searchParams', () => {
  it('names the mode, limit and modules only when they are asked for', () => {
    expect(searchParams('blue cafe')).toBe('q=blue+cafe');
    expect(searchParams('x', { mode: 'any', limit: 10, modules: ['a', 'b'] })).toBe('q=x&mode=any&limit=10&modules=a%2Cb');
  });
});

describe('portalsToAsk', () => {
  it('asks the portals this person may open here, the open one first', () => {
    expect(portalsToAsk(session.apps, acme, 'hr').map((a) => a.id)).toEqual(['hr', 'crm']);
    expect(portalsToAsk(session.apps, session.orgs[1]!, 'crm').map((a) => a.id)).toEqual(['crm']);
  });
});

describe('addresses', () => {
  it('stay in the open portal, or leave for the portal of the result', () => {
    expect(pageHref(crm!, acme, 'crm', 'leads', { module: 'leads', id: 'a b' })).toBe('/o/acme/leads?openRecord=leads%3Aa%20b');
    expect(pageHref(crm!, acme, 'crm', null)).toBe('/o/acme');
    expect(pageHref(hr!, acme, 'crm', 'people')).toBe('https://hr.dashapp.cloud/o/acme/people');
    expect(pageHref(hr!, acme, 'crm', 'overview', { module: 'people', id: '1' })).toBe('https://hr.dashapp.cloud/o/acme?openRecord=people%3A1');
  });
});

describe('rowsOf', () => {
  const state: PortalState = { app: hr!, status: 'done', answer: answer('hr', 'HR', [hit({ title: 'Meera', via: 'Platform', matches: [] })], [{ section: 'leave', label: 'Leave', group: 'People', module: null, description: 'Time off', score: 55 }]) };
  it('makes a row of every page and record, with where it is and where it leads', () => {
    const rows = rowsOf(state, acme, 'crm');
    expect(rows.map((r) => [r.kind, r.title, r.where, r.external])).toEqual([['page', 'Leave', 'HR › People', true], ['record', 'Meera', 'HR › Leads', true]]);
    expect(rows[1]!.snippet).toBe('Platform');
    expect(rows[1]!.href).toBe('https://hr.dashapp.cloud/o/acme/leads?openRecord=leads%3Al1');
    expect(rowsOf({ app: hr!, status: 'failed' }, acme, 'crm')).toEqual([]);
  });
  it('shows what matched, else the record it links to, else its first fact, else nothing', () => {
    const snippets = (records: RecordHit[]) => rowsOf({ app: crm!, status: 'done', answer: answer('crm', 'CRM', records) }, acme, 'crm').map((r) => r.snippet);
    expect(snippets([
      hit({ via: 'Platform' }), hit({ via: null }), hit({ via: null, matches: [] }), hit({ via: null, matches: [], facts: [] }),
    ])).toEqual(['Lucknow', 'Lucknow', 'City: Lucknow', '']);
  });
  it('gives the AI the facts of a record, and the record it links to', () => {
    expect(sourceOf(rowsOf(state, acme, 'crm')[1]!)).toEqual({ portal: 'HR', module: 'Leads', title: 'Meera', facts: ['Linked to: Platform', 'City: Lucknow', 'Status: Hot'] });
    expect(sourceOf(rowsOf(state, acme, 'crm')[0]!).facts).toEqual([]);
  });
});

describe('portalRows', () => {
  it('offers a portal whose name holds a word, but not the open one or one that is not theirs', () => {
    expect(portalRows(session.apps, acme, 'crm', 'hr').map((r) => r.title)).toEqual(['HR']);
    expect(portalRows(session.apps, acme, 'hr', 'hr')).toEqual([]);
    expect(portalRows(session.apps, acme, 'crm', 'finance')).toEqual([]);
    expect(portalRows(session.apps, acme, 'crm', 'the')).toEqual([]);
    expect(finance).toBeDefined();
  });
});

describe('pickSources', () => {
  it('takes the best records, but not all of them from one portal', () => {
    const many = Array.from({ length: 12 }, (_, i) => hit({ id: `c${i}`, score: 100 - i }));
    const states: PortalState[] = [
      { app: crm!, status: 'done', answer: answer('crm', 'CRM', many) },
      { app: hr!, status: 'done', answer: answer('hr', 'HR', [hit({ id: 'h1', score: 10 })]) },
    ];
    const picked = pickSources(states, acme, 'crm');
    expect(picked.filter((r) => r.portalId === 'crm')).toHaveLength(8);
    expect(picked.some((r) => r.portalId === 'hr')).toBe(true);
    expect(picked[0]!.hit!.score).toBe(100);
  });
});

describe('groupsOf', () => {
  it('puts where to go first, then the records of the open portal, then the others', () => {
    const states: PortalState[] = [
      { app: hr!, status: 'done', answer: answer('hr', 'HR', [hit({ id: 'h', score: 99 })], [{ section: 'leave', label: 'Leave', group: null, module: null, description: null, score: 80 }]) },
      { app: crm!, status: 'done', answer: answer('crm', 'CRM', [hit({ id: 'a', score: 50 }), hit({ id: 'b', score: 40 }), hit({ id: 'c' })]) },
      { app: finance!, status: 'failed' },
    ];
    const groups = groupsOf(states, acme, session.apps, 'crm', 'hr', 2);
    expect(groups.map((g) => g.id)).toEqual(['places', 'crm', 'hr']);
    expect(groups[1]!.rows).toHaveLength(2);
    expect(groups[1]!.more).toBe(1);
    expect(groups[0]!.rows.map((r) => r.kind)).toEqual(['page', 'portal']);
  });

  it('puts the open portal first whatever the order its answer came in, and the others by their best result', () => {
    const page = [{ section: 'deals', label: 'Deals', group: null, module: null, description: null, score: 10 }];
    const states: PortalState[] = [
      { app: hr!, status: 'done', answer: answer('hr', 'HR', [hit({ id: 'h', score: 20 })], [{ ...page[0]!, score: 70 }]) },
      { app: finance!, status: 'done', answer: answer('finance', 'Finance', [hit({ id: 'f', score: 30 })]) },
      { app: crm!, status: 'done', answer: answer('crm', 'CRM', [hit({ id: 'c', score: 1 })], page) },
      { app: hr!, status: 'done', answer: answer('hr', 'HR', [hit({ id: 'h2', score: 25 })]) },
    ];
    const groups = groupsOf(states, acme, session.apps, 'crm', 'deals');
    expect(groups.map((g) => g.id)).toEqual(['places', 'crm', 'finance', 'hr', 'hr']);
    expect(groups[0]!.rows.map((r) => r.title)).toEqual(['Deals', 'Deals']);
  });
});

describe('marked', () => {
  it('splits a text at the words, whatever their case, and takes characters of a pattern as text', () => {
    expect(marked('Cafe Blue in Blue street', ['blue'])).toEqual([
      { text: 'Cafe ', hit: false }, { text: 'Blue', hit: true }, { text: ' in ', hit: false }, { text: 'Blue', hit: true }, { text: ' street', hit: false },
    ]);
    expect(marked('a (b)', ['(b)'])).toEqual([{ text: 'a ', hit: false }, { text: '(b)', hit: true }]);
    expect(marked('nothing', [])).toEqual([{ text: 'nothing', hit: false }]);
  });
});

describe('recent searches', () => {
  it('keeps the last six, once each, and forgets them on request', () => {
    ['one', 'two', 'one', 'x', 'three', 'four', 'five', 'six', 'seven'].forEach(rememberSearch);
    expect(recentSearches()).toEqual(['seven', 'six', 'five', 'four', 'three', 'one']);
    forgetSearches();
    expect(recentSearches()).toEqual([]);
    window.localStorage.setItem('dashapp.search.recent', '{"nope":1}');
    expect(recentSearches()).toEqual([]);
    window.localStorage.setItem('dashapp.search.recent', 'not json');
    expect(recentSearches()).toEqual([]);
  });
});

describe('searchAll', () => {
  const portals = (table: Record<string, () => Response | Promise<Response>>) => {
    const calls: Array<{ url: string; credentials?: RequestCredentials }> = [];
    vi.stubGlobal('fetch', vi.fn(async (input: string, init: RequestInit = {}) => {
      calls.push({ url: String(input), credentials: init.credentials });
      const host = String(input).startsWith('/') ? 'self' : new URL(String(input)).host;
      return (table[host] ?? (() => jsonResponse({ error: 'no' }, 500)))();
    }));
    return calls;
  };

  it('asks every portal, the others with the sign-in, and tells each answer as it comes', async () => {
    const calls = portals({
      self: () => jsonResponse(answer('crm', 'CRM', [hit()])),
      'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [hit({ id: 'h' })])),
    });
    const heard: string[] = [];
    const states = await searchAll(session.apps, acme, 'crm', 'blue', { limit: 5 }, new AbortController().signal, (s) => heard.push(`${s.app.id}:${s.status}`));
    expect(states.map((s) => s.status)).toEqual(['done', 'done']);
    expect(heard.sort()).toEqual(['crm:done', 'hr:done']);
    expect(calls.find((c) => c.url.startsWith('https://hr'))).toEqual({ url: 'https://hr.dashapp.cloud/api/o/acme/search?q=blue&limit=5', credentials: 'include' });
    expect(calls.find((c) => c.url.startsWith('/api'))!.credentials).toBe('same-origin');
  });

  it('never fails because of one portal: it is skipped when it says no, failed when it breaks', async () => {
    portals({ self: () => jsonResponse(answer('crm', 'CRM', [])), 'hr.dashapp.cloud': () => jsonResponse({ error: 'No' }, 403) });
    const org = { ...acme, portals: ['crm', 'hr', 'finance'] };
    const states = await searchAll(session.apps, org, 'crm', 'blue', {}, new AbortController().signal, () => undefined);
    expect(states.map((s) => [s.app.id, s.status])).toEqual([['crm', 'done'], ['hr', 'skipped'], ['finance', 'failed']]);
  });

  it('stops asking the portals when it is stopped while they are still answering', async () => {
    vi.stubGlobal('fetch', vi.fn((_: string, init: RequestInit = {}) => new Promise<Response>((_resolve, reject) => {
      init.signal?.addEventListener('abort', () => reject(new Error('aborted')));
    })));
    const stop = new AbortController();
    const heard = vi.fn();
    const done = searchAll(session.apps, acme, 'crm', 'blue', {}, stop.signal, heard);
    stop.abort();
    expect((await done).map((s) => s.status)).toEqual(['failed', 'failed']);
    expect(heard).not.toHaveBeenCalled();
  });

  it('says nothing once it was stopped', async () => {
    portals({ self: () => jsonResponse(answer('crm', 'CRM', [])), 'hr.dashapp.cloud': () => jsonResponse(answer('hr', 'HR', [])) });
    const stop = new AbortController();
    stop.abort();
    const heard = vi.fn();
    await searchAll(session.apps, acme, 'crm', 'blue', {}, stop.signal, heard);
    expect(heard).not.toHaveBeenCalled();
  });
});
