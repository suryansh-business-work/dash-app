/**
 * One organization cannot reach another: the owner of organization B, signed in and with an AI app of their own, tries
 * every route and tool of calls.ts on the records organization A made in the tests before. Each is tried twice: in B's own
 * organization with A's ids, and in A's organization with B's sign-in. Everything must be refused, no answer may hold
 * anything of A, and A's databases must be the same afterwards, document by document.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { A, B, people } from '../people.ts';
import { definitionOf } from '../portals.ts';
import { recordValues } from '../values.ts';
import { ELSEWHERE, ENGINE_TOOLS, NO_FORM, PLAIN_TOOLS, PUBLIC, SHARED, SIGNED_IN, TEAM, TOOLS, recordTools, type Call } from './calls.ts';
import { fill, TENANTED, type Ids } from './fill.ts';
import { PHONE, type Row, type Together, type Values } from './portals.ts';

type Tenanted = (typeof TENANTED)[number];
type Said = { status: number; text: string };

const REFUSED = [403, 404, 422];
/** What the tests before and `fill` wrote in organization A. */
const WORDS = ['Ida Moe', 'Ravi Iyer', 'Asha', 'Kabir', 'Casa', 'Hill Road', 'Lake Road', 'North', PHONE.slice(3)];
/** Collections that only say that somebody asked. */
const NOISE = /^_(mcp_audit|usage|presence|traffic|outbox|inbox|events|blocked)/;

const HOLE = /\{(our\.)?([\w-]+)\}/g;
/** Is this call about something of organization A? */
const names = (call: Call) => [...JSON.stringify(call).matchAll(HOLE)].some((hole) => !hole[1]);
/** A call with its ids filled in. */
function filled<T>(what: T, theirs: Ids, ours: Ids): T {
  return JSON.parse(JSON.stringify(what).replace(HOLE, (hole, our: string | undefined, key: string) => {
    const id = (our ? ours : theirs).get(key);
    if (!id) throw new Error(`fill.ts makes nothing for ${hole}`);
    return id;
  })) as T;
}
const split = (ask: string): [string, string] => [ask.slice(0, ask.indexOf(' ')), ask.slice(ask.indexOf(' ') + 1)];

/** Every route in the routers of a portal, as `GET /o/{org}/dine/orders/{id}`. */
function routesOf(id: Tenanted): string[] {
  const dir = join(import.meta.dirname, '../../../portals', id, 'server/src');
  return readdirSync(dir, { recursive: true, encoding: 'utf8' }).filter((file) => file.endsWith('.rs') && !/(^|\/)tests(\/|\.rs)/.test(file)).flatMap((file) => {
    let code = readFileSync(join(dir, file), 'utf8');
    const under = (/let at = \|path: &str\| format!\("([^"]+)"\)/.exec(code)?.[1] ?? '').replaceAll('{{', '{').replaceAll('}}', '}');
    // A router of one address may name it first.
    code = code.replace(/\.route\(at,/g, `.route("${/let at = "([^"]+)"/.exec(code)?.[1] ?? ''}",`);
    return [...code.matchAll(/\.route\(\s*(&at\()?"([^"]*)"\)?,\s*([^\n]*)/g)].flatMap(([, at, path, does]) => {
      const methods = does!.includes('rules_route') ? ['get', 'put'] : [...does!.matchAll(/\b(get|post|put|patch|delete)\(/g)].map((m) => m[1]!);
      return methods.map((method) => `${method.toUpperCase()} ${at ? under.replace('{path}', path!) : path}`);
    });
  });
}
const asPattern = (route: string) => new RegExp(`^${route.replace(/\{\*\w+\}/g, '.+').replace(/\{\w+\}/g, '[^/]+')}$`);

/** One record more, to delete: that gives a job to undo. */
const SPARE: Record<Tenanted, [string, Values]> = {
  fleet: ['fees', { base: 1 }], dine: ['ingredients', { unit: 'kg' }], salon: ['levels', {}], customers: ['rewards', { points: 1, days: 1 }],
};

export function isolationTests(t: Together): void {
  const theirs = {} as Record<Tenanted, Ids>;
  let ours: Record<Tenanted, Ids>;
  let session = '';
  /** What B was refused, and the same call as the owner of the records makes it. */
  const refusals: { what: string; said: Said; asOwner: () => Promise<Said> }[] = [];
  const team = async (id: Tenanted, call: Call, person = people.stranger, org = B.slug): Promise<Said> => {
    const [method, path] = split(call[0]);
    const { status, body } = await t.as(id, person, org).call(method, path, call[1] ?? undefined);
    return { status, text: JSON.stringify(body) };
  };
  const app = async (id: Tenanted, call: Call, key = session, org = B.slug): Promise<Said> => {
    const { status, body } = await t.app(id, ...split(call[0]), call[1] ?? undefined, key, org);
    return { status, text: JSON.stringify(body) };
  };
  const ai = async (id: Tenanted, call: Call, person = people.stranger, org = B.slug): Promise<Said> => {
    const { ok, text } = await t.ask(id, call[0], { ...call[1], ...((await writes(id)).get(call[0])) }, person, org);
    return { status: ok ? 200 : 422, text };
  };
  /** What a write tool wants besides its own arguments. */
  const known = new Map<Tenanted, Map<string, Values>>();
  const writes = async (id: Tenanted) => {
    if (!known.has(id)) {
      known.set(id, new Map((await t.tools(id)).map(({ name, inputSchema: { properties = {} } }) => [
        name, { ...('reason' in properties && { reason: 'a test' }), ...('confirm' in properties && { confirm: true }) },
      ])));
    }
    return known.get(id)!;
  };

  /** The team's own routes, and the engine's for the records of every module. */
  const teamCalls = (id: Tenanted): Call[] => [
    ...TEAM[id].map(([ask, ...rest]): Call => [ask.replace(' ', ` /${id}/`), ...rest]),
    ...definitionOf(id).modules.flatMap((m): Call[] => {
      const path = `/m/${m.id}/{${m.id}}`;
      const read: Call[] = [[`GET ${path}`], [`GET /m/${m.id}`], [`GET /changes/${m.id}?record={${m.id}}`]];
      if (m.writes === 'extension') return read;
      const linked = m.fields.filter((f) => f.type === 'ref');
      const links = Object.fromEntries(linked.map((f) => [f.key, `{${f.module}}`]));
      return [
        ...read, [`PUT ${path}`, { version: 1, values: {} }], [`DELETE ${path}?version=1`],
        [`POST /bulk-delete/${m.id}`, { ids: [`{${m.id}}`] }, 400],
        ...(linked.length ? [[`POST /m/${m.id}`, { values: { ...recordValues(m, 7, new Map(), { only: 'required' }), ...links } }] as const] : []),
      ];
    }),
    [`POST /m/${SPARE[id][0]}/{gone}/restore`, {}],
    ...(id === 'dine' ? [['GET /files/{photo}'], ['POST /m/branches', { values: { name: 'South two', opens: '10:00', closes: '20:00', takes: ['takeaway'], photo: { id: '{photo}' } } }]] as const : []),
  ];
  const toolCalls = (id: Tenanted): Call[] => [
    ...TOOLS[id], ...ENGINE_TOOLS, ...Object.entries(PLAIN_TOOLS),
    ...definitionOf(id).modules.flatMap((m): Call[] => [
      ...(m.writes === 'extension' ? recordTools(m.id, `{${m.id}}`).slice(0, 1) : recordTools(m.id, `{${m.id}}`)),
      ['list_records', { module: m.id }], ['record_changes', { module: m.id, id: `{${m.id}}` }],
      ...(m.writes === 'extension' ? [] : [['delete_records', { module: m.id, ids: [`{${m.id}}`] }] as const]),
    ]),
  ];

  /** Refused, or an answer that holds nothing of organization A. */
  function check(id: Tenanted, call: Call, said: Said, allowed: readonly number[]): void {
    const sent = JSON.stringify(call);
    const what = `${id}: ${sent} answered ${said.status} ${said.text.slice(0, 400)}`;
    expect.soft(allowed, what).toContain(said.status);
    const marks = [...WORDS, ...TENANTED.flatMap((p) => [...theirs[p].values()])].filter((mark) => mark && !sent.includes(mark));
    expect.soft(marks.filter((mark) => said.text.includes(mark)), what).toEqual([]);
  }

  /** Every document of organization A in a portal's database. */
  async function kept(id: Tenanted): Promise<Record<string, string[]>> {
    const { db } = t.at[id];
    const all = (await db.collections()).filter((c) => !NOISE.test(c.collectionName));
    const found = await Promise.all(all.map(async (c) => [c.collectionName, (await c.find().toArray()).map((d) => JSON.stringify(d)).filter((d) => d.includes(A.slug)).sort()] as const));
    return Object.fromEntries(found.filter(([, docs]) => docs.length).sort(([a], [b]) => a.localeCompare(b)));
  }
  const everything = async () => Object.fromEntries(await Promise.all(TENANTED.map(async (id) => [id, await kept(id)] as const)));

  test('both organizations have every kind of record', async () => {
    const phone = '+918000000002';
    session = await t.signIn(phone, 'South guest', people.stranger, B.slug);
    ours = await fill(t, { who: people.stranger, org: B.slug, name: 'South', phone, session });
    const more = await fill(t, { who: people.owner, org: A.slug, name: 'North', phone: PHONE, session: t.guest.session });
    for (const id of TENANTED) {
      // Of organization A the oldest record: the one the flows made, where they made one.
      theirs[id] = new Map(more[id]);
      for (const { id: module } of definitionOf(id).modules) {
        const oldest = (await t.rows(id, module)).at(-1)!;
        if (!(id === 'dine' && ['branches', 'tables'].includes(module))) theirs[id].set(module, oldest.id); // the table has its code
      }
      const [module, values] = SPARE[id];
      const spare = await t.add(id, module, { name: 'North spare', ...values });
      const reason = 'a test';
      theirs[id].set('gone', spare).set('job', (await t.tool<{ job: string }>(id, 'delete_records', { module, ids: [spare], reason, confirm: true })).job);
      theirs[id].set('link', (await t.tool<Row>(id, 'share_dashboard', { dashboard: 'overview', label: 'North TV', days: 1, reason, confirm: true })).id);
      theirs[id].set('member', people.member.email);
    }
  });

  test('the check knows every route and every tool', async () => {
    for (const id of TENANTED) {
      const tried = [
        ...TEAM[id].map(([ask]) => ask.replace(' ', ` /o/org/${id}/`)), ...PUBLIC[id].map(([ask]) => ask.replace(' ', ` /public/${id}/org`)),
      ].map((ask) => ask.split('?')[0]!);
      const routes = routesOf(id);
      expect(routes.length, id).toBeGreaterThan(5);
      expect(routes.filter((route) => !SHARED.includes(route) && !tried.some((ask) => asPattern(route).test(ask))), `routes of ${id} missing in calls.ts`).toEqual([]);
      const tools = new Set([...toolCalls(id).map(([name]) => name), 'create_record', 'save_org_list', 'share_dashboard']);
      expect((await t.tools(id)).map((x) => x.name).filter((name) => !tools.has(name)), `tools of ${id} missing in calls.ts`).toEqual([]);
    }
  });

  test('another organization reaches nothing of it, by any route or tool', async () => {
    test.setTimeout(300_000);
    const before = await everything();
    const { owner } = people;
    /** Tries a call that names something of A in B's organization, where only `allowed` may be the answer. */
    const refuse = async (id: Tenanted, call: Call, ask: (call: Call) => Promise<Said>, allowed: readonly number[], asOwner?: (call: Call) => Promise<Said>) => {
      const own = filled(call, theirs[id], ours[id]);
      const said = await ask(own);
      check(id, own, said, allowed);
      if (asOwner && names(call) && said.status >= 400) refusals.push({ what: `${id}: ${JSON.stringify(call)}`, said, asOwner: () => asOwner(filled(call, theirs[id], theirs[id])) });
    };
    // Customers last: its list ends the customer's session. The team last: a table gets a new code.
    for (const id of [...TENANTED].reverse()) {
      const plain = (call: Call) => (names(call) ? REFUSED : [200]);
      for (const call of PUBLIC[id]) {
        if (SIGNED_IN.test(split(call[0])[1])) {
          const noKey = [call[2] === NO_FORM ? NO_FORM : 401];
          await refuse(id, call, (c) => app(id, c, session, A.slug), noKey);
          await refuse(id, call, (c) => app(id, c, t.guest.session, B.slug), noKey);
        }
        await refuse(id, call, (c) => app(id, c), call[2] ? [call[2]] : plain(call), (c) => app(id, c, t.guest.session, A.slug));
      }
      for (const call of teamCalls(id)) {
        const own = split(call[0])[1].startsWith(`/${id}/`) || call[0].startsWith('POST /m/');
        if (call[2] !== ELSEWHERE) await refuse(id, call, (c) => team(id, c), call[2] ? [call[2]] : plain(call), own ? (c) => team(id, c, c[0].includes('/ride/') ? people.member : owner, A.slug) : undefined);
        await refuse(id, call, (c) => team(id, c, people.stranger, A.slug), [403]);
      }
      for (const call of toolCalls(id)) {
        const own = TOOLS[id].includes(call);
        await refuse(id, call, (c) => ai(id, c), call[2] === 200 || !names(call) ? [200] : [422], own ? (c) => ai(id, c, owner, A.slug) : undefined);
        if (!['whoami', 'list_organizations'].includes(call[0])) await refuse(id, call, (c) => ai(id, c, people.stranger, A.slug), [422]);
      }
    }
    const market = await fetch(`${t.at.dine.url}/api/public/dine-market`);
    expect(await market.text(), 'nobody chose to be listed').not.toContain(A.slug);
    // The jobs that deleted nothing are over by now, too.
    await expect.poll(everything, { timeout: 5_000 }).toEqual(before);
  });

  // Without this a call with a wrong body would pass as refused, though nobody looked whose record it names.
  test('those calls were good ones: the owner of the records gets another answer', async () => {
    test.setTimeout(300_000);
    expect(refusals.length).toBeGreaterThan(100);
    const again = async (some: typeof refusals) => {
      await Promise.all(some.map(async ({ what, said, asOwner }) => expect.soft(await asOwner(), what).not.toEqual(said)));
    };
    // These wait long for portals that do not run here, so they wait together.
    const slow = ({ what }: { what: string }) => /customers: .*(suggest|google|\/read|draft_review)/.test(what);
    for (const one of refusals.filter((r) => !slow(r))) await again([one]);
    await again(refusals.filter(slow));
  });
}
