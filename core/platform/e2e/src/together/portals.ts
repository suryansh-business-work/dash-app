/**
 * Several portals at once, each with its own server and database, and what people do there: the team through the API,
 * customers with an app's key, AI apps through MCP, a rider at the door. Used by tests/together.spec.ts alone.
 */
import { createHash, randomBytes } from 'node:crypto';
import { expect } from '@playwright/test';
import { Api } from '../api.ts';
import { A, B, people } from '../people.ts';
import { seedTenantsByEvents } from '../seed.ts';
import { startPortal, type Person, type PortalServer } from '../server.ts';

export const PORTALS = ['customers', 'dine', 'salon', 'developers', 'fleet'] as const; // fleet last: the member works there
export type Id = (typeof PORTALS)[number];
export type Values = Record<string, unknown>;
export type Row = { id: string; values: Values };
export type Job = { id: string; stops: { id: string; kind: string }[] };
export const jobOf = (id: string, stops: Row[]): Job => ({ id, stops: stops.map((s) => ({ id: s.id, kind: String(s.values.kind) })) });
export type Tool = { name: string; inputSchema: { properties?: Record<string, unknown> } };
type Reply = { result?: { isError?: boolean; content: { text: string }[]; tools?: Tool[] }; error?: { message: string } };

export const PHONE = '+919876543210';
export const HERE = { lat: 26.85, lng: 80.95 };
export const HOME = { address: '2 Lake Road, 226001', lat: 26.8635, lng: 80.95 };
/** An outside system's order: one pickup, two drops. */
export const STOPS = [
  { kind: 'pickup', name: 'Shop', address: '1 Hill Road', ...HERE },
  { kind: 'drop', name: 'Ida', phone: PHONE, ...HOME },
  { kind: 'drop', name: 'Ben', phone: '+919000000001', address: '3 Lake Road, 226001', lat: 26.864, lng: 80.95 },
];

export const today = () => new Date().toISOString().slice(0, 10);
export const tomorrow = () => new Date(Date.now() + 86_400_000).toISOString().slice(0, 10);

/** Waits for what other portals send. */
export async function until<T>(what: string, look: () => Promise<T | undefined>): Promise<T> {
  let found: T | undefined;
  await expect.poll(async () => { found = await look(); return found !== undefined; }, { message: what, timeout: 30_000 }).toBe(true);
  return found!;
}

/** The owner of each organization has connected an AI app: a personal token, kept here as `mcp.access.snapshot` would have it (engine/src/mcp_access.rs). */
async function connectAi(server: PortalServer, tokens: Map<string, string>): Promise<void> {
  const grants = [[A.slug, people.owner], [B.slug, people.stranger]] as const;
  await server.db.collection<{ _id: string }>('_mcp_grants').insertMany(grants.map(([org, { email, name }]) => ({
    _id: `e2e-${org}`, org, email, name, client: 'An AI app', portals: [server.id], write: true,
    hash: createHash('sha256').update(tokens.get(email)!).digest('hex'), expiresAt: new Date(Date.now() + 3_600_000), revoked: false, version: 1,
  })));
}

export function together() {
  const at = {} as Record<Id, PortalServer>;
  /** The session key of the customer of organization A. */
  const guest = { session: '' };
  const tokens = new Map([people.owner, people.stranger].map((p) => [p.email, `dash_pat_${randomBytes(24).toString('hex')}`]));

  async function start(): Promise<void> {
    for (const server of await Promise.all(PORTALS.map((id) => startPortal(id)))) at[server.id as Id] = server;
    for (const id of PORTALS) await seedTenantsByEvents(at[id]);
    for (const id of PORTALS) await connectAi(at[id], tokens);
  }

  const as = (id: Id, person: Person = people.owner, org = A.slug) => new Api(at[id].url, org, at[id].signIn(person));
  const add = async (id: Id, module: string, values: Values) => (await as(id).must<Row>('POST', `/m/${module}`, { values })).id;
  const rows = async (id: Id, module: string) => (await as(id).must<{ items: Row[] }>('GET', `/m/${module}?pageSize=100`)).items;

  /** A customer's app: `path` within the portal's public address. */
  async function app<T = Values>(id: Id, method: string, path: string, body?: unknown, key = guest.session, org = A.slug): Promise<{ status: number; body: T }> {
    const answer = await fetch(`${at[id].url}/api/public/${id}/${org}${path}`, {
      method,
      headers: { 'x-portal-request': '1', 'x-customer-session': key, ...(body ? { 'content-type': 'application/json' } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    });
    const text = await answer.text();
    const json = answer.headers.get('content-type')?.includes('json');
    return { status: answer.status, body: (json ? JSON.parse(text) : text) as T };
  }
  async function done<T = Values>(...ask: Parameters<typeof app>): Promise<T> {
    const answer = await app<T>(...ask);
    expect(answer.status, `${ask[1]} ${ask[2]}: ${JSON.stringify(answer.body)}`).toBeLessThan(300);
    return answer.body;
  }

  /** A customer signs in with the code they were sent; `who` owns the business. */
  /** The code that was sent to a phone last. */
  async function codeFor(phone: string, who: Person = people.owner, org = A.slug): Promise<string> {
    const { items } = await as('customers', who, org).must<{ items: Row[] }>('GET', '/m/notices?pageSize=100');
    return /\b\d{6}\b/.exec(String(items.find((n) => n.values.kind === 'code' && n.values.phone === phone)!.values.body))![0];
  }

  async function signIn(phone: string, name: string, who: Person = people.owner, org = A.slug): Promise<string> {
    await done('customers', 'POST', '/code', { phone }, '', org);
    const code = await codeFor(phone, who, org);
    return (await done<{ session: string }>('customers', 'POST', '/verify', { phone, code, name }, '', org)).session;
  }

  /** The rider takes the offer of `reference`; the job with its stops. */
  async function takeOffer(reference: string): Promise<Job> {
    const ravi = as('fleet', people.member);
    const job = await until(`a job for ${reference}`, async () => (await rows('fleet', 'jobs')).find((j) => j.values.reference === reference));
    const offer = await until('an offer', async () => (
      (await ravi.must<{ offers: { id: string; number: string }[] }>('GET', '/fleet/ride')).offers.find((o) => o.number === job.values.number)
    ));
    const day = await ravi.must<{ jobs: { id: string; stops: Row[] }[] }>('POST', `/fleet/ride/offers/${offer.id}`, { yes: true });
    return jobOf(job.id, day.jobs.find((j) => j.id === job.id)!.stops);
  }
  /** The code the customer got, as an owner may see it. */
  const codeOf = async (job: string, stop: string) => (
    (await as('fleet').must<{ stops: { id: string; code: string }[] }>('GET', `/fleet/jobs/${job}`)).stops.find((s) => s.id === stop)!.code
  );
  /** The rider picks up, then gives the goods out for each customer's code. */
  async function bring(job: Job): Promise<void> {
    const ravi = as('fleet', people.member);
    for (const stop of job.stops) {
      const proof = stop.kind === 'drop' ? { code: await codeOf(job.id, stop.id), receivedBy: 'x' } : {};
      await ravi.must('POST', `/fleet/ride/stops/${stop.id}`, { status: 'done', ...proof });
    }
  }
  const status = async (job: string) => (await rows('fleet', 'jobs')).find((j) => j.id === job)!.values.status;

  /** One request of `person`'s AI app to a portal's MCP address. */
  async function mcp(id: Id, method: string, params: Values, person: Person): Promise<Reply> {
    const answer = await fetch(`${at[id].url}/mcp`, {
      method: 'POST',
      headers: { authorization: `Bearer ${tokens.get(person.email)}`, 'content-type': 'application/json', accept: 'application/json, text/event-stream', 'mcp-protocol-version': '2025-11-25' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    });
    const text = await answer.text();
    const line = text.split('\n').filter((l) => l.startsWith('data:')).map((l) => l.slice(5).trim()).find((l) => l.includes('"id":1')) ?? text;
    expect(line, `${id} ${method}`).toMatch(/^\{/);
    return JSON.parse(line) as Reply;
  }
  const tools = async (id: Id) => (await mcp(id, 'tools/list', {}, people.owner)).result!.tools!;
  /** What a tool says, and whether it did it. */
  async function ask(id: Id, name: string, args: Values, person: Person = people.owner, org = A.slug): Promise<{ ok: boolean; text: string }> {
    const { result, error } = await mcp(id, 'tools/call', { name, arguments: { org, ...args } }, person);
    return { ok: !!result && !result.isError, text: error?.message ?? result!.content[0]!.text };
  }
  /** The answer of a tool the owner's AI app uses in organization A. */
  async function tool<T = Values>(id: Id, name: string, args: Values = {}): Promise<T> {
    const said = await ask(id, name, args);
    expect(said.ok, `${name}: ${said.text}`).toBe(true);
    return JSON.parse(said.text) as T;
  }

  return { at, guest, start, as, add, rows, app, done, signIn, codeFor, takeOffer, codeOf, bring, status, tools, ask, tool };
}
export type Together = ReturnType<typeof together>;
