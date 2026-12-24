/**
 * Several portals at once, each with its own server and database, joined only by events, as in production: what one
 * portal does shows in the next. It needs RabbitMQ (`TEST_AMQP_URL`) and the portals below, built. It runs
 * by itself (`E2E_TOGETHER=1`): two servers of one portal would share its queue.
 */
import { expect, test } from '@playwright/test';
import { Api } from '../src/api.ts';
import { A, B, people } from '../src/people.ts';
import { portalIds } from '../src/portals.ts';
import { seedTenantsByEvents } from '../src/seed.ts';
import { AMQP_URL, startPortal, type Person, type PortalServer } from '../src/server.ts';

const PORTALS = ['customers', 'dine', 'salon', 'developers', 'fleet'] as const; // fleet last: the member works there
type Id = (typeof PORTALS)[number];
type Values = Record<string, unknown>;
type Row = { id: string; values: Values };
type Job = { id: string; stops: { id: string; kind: string }[] };

const PHONE = '+919876543210';
const HERE = { lat: 26.85, lng: 80.95 };
const HOME = { address: '2 Lake Road, 226001', lat: 26.8635, lng: 80.95 };

/** Waits for what other portals send. */
async function until<T>(what: string, look: () => Promise<T | undefined>): Promise<T> {
  let found: T | undefined;
  await expect.poll(async () => { found = await look(); return found !== undefined; }, { message: what, timeout: 30_000 }).toBe(true);
  return found!;
}

if (process.env.E2E_TOGETHER && AMQP_URL && PORTALS.every((id) => portalIds().includes(id))) {
  test.describe.serial('portals together', { tag: '@fleet' }, () => {
    const at = {} as Record<Id, PortalServer>;
    let session = '';
    let branch = '';
    let dish = '';

    const as = (id: Id, person: Person = people.owner, org = A.slug) => new Api(at[id].url, org, at[id].signIn(person));
    const add = async (id: Id, module: string, values: Values) => (await as(id).must<Row>('POST', `/m/${module}`, { values })).id;
    const rows = async (id: Id, module: string) => (await as(id).must<{ items: Row[] }>('GET', `/m/${module}?pageSize=100`)).items;

    /** A customer's app: `path` within the portal's public address. */
    async function app<T = Values>(id: Id, method: string, path: string, body?: unknown, key = session, org = A.slug): Promise<{ status: number; body: T }> {
      const answer = await fetch(`${at[id].url}/api/public/${id}/${org}${path}`, {
        method,
        headers: { 'x-portal-request': '1', 'x-customer-session': key, ...(body ? { 'content-type': 'application/json' } : {}) },
        body: body ? JSON.stringify(body) : undefined,
      });
      return { status: answer.status, body: await answer.json() as T };
    }
    async function done<T = Values>(...ask: Parameters<typeof app>): Promise<T> {
      const answer = await app<T>(...ask);
      expect(answer.status, `${ask[1]} ${ask[2]}: ${JSON.stringify(answer.body)}`).toBeLessThan(300);
      return answer.body;
    }

    /** The rider takes the offer of `reference`; the job with its stops. */
    async function takeOffer(reference: string): Promise<Job> {
      const ravi = as('fleet', people.member);
      const job = await until(`a job for ${reference}`, async () => (await rows('fleet', 'jobs')).find((j) => j.values.reference === reference));
      const offer = await until('an offer', async () => (
        (await ravi.must<{ offers: { id: string; number: string }[] }>('GET', '/fleet/ride')).offers.find((o) => o.number === job.values.number)
      ));
      const day = await ravi.must<{ jobs: Job[] }>('POST', `/fleet/ride/offers/${offer.id}`, { yes: true });
      return day.jobs.find((j) => j.id === job.id)!;
    }
    /** The code the customer got, as an owner may see it. */
    const codeOf = async (job: string, stop: string) => (
      (await as('fleet').must<{ stops: { id: string; code: string }[] }>('GET', `/fleet/jobs/${job}`)).stops.find((s) => s.id === stop)!.code
    );
    const status = async (job: string) => (await rows('fleet', 'jobs')).find((j) => j.id === job)!.values.status;

    /** The operator's MCP address: a tool with its answer. */
    async function tool<T>(id: Id, name: string, args: Values): Promise<T> {
      const answer = await fetch(`${at[id].url}/mcp`, {
        method: 'POST',
        headers: { authorization: `Bearer ${at[id].mcpToken}`, 'content-type': 'application/json', accept: 'application/json, text/event-stream', 'mcp-protocol-version': '2025-11-25' },
        body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }),
      });
      const text = await answer.text();
      const line = text.split('\n').filter((l) => l.startsWith('data:')).map((l) => l.slice(5).trim()).find((l) => l.includes('"id":1')) ?? text;
      const said = JSON.parse(line) as { result?: { isError?: boolean; content: { text: string }[] } };
      expect(said.result && !said.result.isError, line).toBe(true);
      return JSON.parse(said.result!.content[0]!.text) as T;
    }

    test.beforeAll(async () => {
      test.setTimeout(180_000);
      for (const server of await Promise.all(PORTALS.map((id) => startPortal(id)))) at[server.id as Id] = server;
      for (const id of PORTALS) await seedTenantsByEvents(at[id]);
      const rules = await as('customers').must<Values>('GET', '/customers/settings');
      await as('customers').must('PUT', '/customers/settings', { ...rules, loyaltyOn: true, spendPerPoint: 10 });
      branch = await add('dine', 'branches', { name: 'Casa', city: 'Lucknow', address: '1 Hill Road', ...HERE, opens: '00:00', closes: '23:59', takes: ['dine-in', 'delivery'], deliveryFee: 40, minutes: 30 });
      dish = await add('dine', 'dishes', { name: 'Pizza', category: 'mains', price: 300, taxPercent: 5, diet: 'veg', station: 'kitchen' });
      await add('fleet', 'riders', { name: 'Ravi Iyer', email: people.member.email, phone: '+919876500001', vehicle: 'bike', active: true });
      await add('fleet', 'fees', { name: 'Standard', base: 40, freeKm: 1, perKm: 10, perStop: 15, codFee: 5, active: true });
      await as('fleet', people.member).must('POST', '/fleet/ride/duty', { on: true, ...HERE });
    });
    test.afterAll(async () => {
      await Promise.all(Object.values(at).map((server) => server.stop()));
    });
    test.afterEach(async ({}, info) => {
      if (info.status === info.expectedStatus) return;
      for (const server of Object.values(at)) await info.attach(`${server.id}.log`, { body: server.log() || 'nothing', contentType: 'text/plain' });
    });

    test('one sign-in opens every app of the organization, and no other organization', async () => {
      await done('customers', 'POST', '/code', { phone: PHONE }, '');
      const sent = (await rows('customers', 'notices')).find((n) => n.values.kind === 'code')!;
      const code = String(sent.values.body).slice(0, 6);
      session = (await done<{ session: string }>('customers', 'POST', '/verify', { phone: PHONE, code, name: 'Ida Moe' }, '')).session;
      for (const id of ['dine', 'salon'] as const) {
        await until(`${id} knows the sign-in`, async () => ((await app(id, 'GET', '/me/screens/home')).status === 200 ? true : undefined));
        expect((await app(id, 'GET', '/me/screens/home', undefined, session, B.slug)).status).toBe(401);
      }
      await done('customers', 'GET', '/me/screens/profile');
    });

    test('a delivery goes from the food app to the kitchen, the rider and the customer page', async () => {
      const dine = as('dine');
      const order = await done<{ id: string; number: string }>('dine', 'POST', '/orders', {
        kind: 'delivery', branch, ...HOME, cashOnDelivery: true, lines: [{ dish, quantity: 2 }],
      });
      await dine.must('POST', `/dine/orders/${order.id}/accept`, {});
      const { tickets } = await dine.must<{ tickets: Row[] }>('GET', `/dine/kitchen?branch=${branch}&station=kitchen`);
      for (let bump = 0; bump < 2; bump += 1) await dine.must('POST', `/dine/tickets/${tickets[0]!.id}/bump`, {});

      const job = await takeOffer(order.number);
      const ravi = as('fleet', people.member);
      await ravi.must('POST', `/fleet/ride/stops/${job.stops[0]!.id}`, { status: 'done' });
      const mine = () => done<{ status: string; rider: string; due: number; total: number }>('dine', 'GET', `/orders/${order.id}`);
      const out = await until('the guest sees the rider', async () => { const o = await mine(); return o.status === 'out' ? o : undefined; });
      expect(out.rider).toBe('Ravi Iyer');

      const drop = `/fleet/ride/stops/${job.stops[1]!.id}`;
      const proof = { status: 'done', collected: out.due, method: 'cash', receivedBy: 'Ida' };
      const real = await codeOf(job.id, job.stops[1]!.id);
      expect((await ravi.call('POST', drop, { ...proof, code: 'none' })).status).toBe(422);
      await ravi.must('POST', drop, { ...proof, code: real });
      expect(await status(job.id)).toBe('delivered');
      const over = await until('the order is paid and done', async () => { const o = await mine(); return o.status === 'completed' ? o : undefined; });
      expect(over.due).toBe(0);

      const ida = await until('the visit counts for the customer', async () => (
        (await rows('customers', 'customers')).find((c) => c.values.spent === over.total && Number(c.values.points) > 0)
      ));
      expect(ida.values.name).toBe('Ida Moe');
      expect(JSON.stringify(await done('customers', 'GET', '/me/screens/profile/history'))).toContain(order.number);
    });

    test('a guest orders from the QR of a table, eats and pays', async () => {
      const dine = as('dine');
      const table = await add('dine', 'tables', { name: 'T1', branch, seats: 2, status: 'free' });
      const code = String((await rows('dine', 'tables')).find((t) => t.id === table)!.values.code);
      const order = await done<{ id: string; number: string }>('dine', 'POST', `/table/${code}/orders`, { guestName: 'Ida', guestPhone: PHONE, lines: [{ dish, quantity: 1 }] }, '');
      await dine.must('POST', `/dine/orders/${order.id}/accept`, {});
      const { tickets } = await dine.must<{ tickets: Row[] }>('GET', `/dine/kitchen?branch=${branch}&station=kitchen`);
      const ticket = tickets.find((t) => t.values.order === order.id)!;
      for (let bump = 0; bump < 2; bump += 1) await dine.must('POST', `/dine/tickets/${ticket.id}/bump`, {});
      await dine.must('POST', `/dine/orders/${order.id}/status`, { status: 'served' });
      const due = (await rows('dine', 'orders')).find((o) => o.id === order.id)!.values.due;
      await dine.must('POST', `/dine/orders/${order.id}/pay`, { amount: due, method: 'upi' });
      await until('the visit is in the history', async () => (
        JSON.stringify(await done('customers', 'GET', '/me/screens/profile/history')).includes(order.number) ? true : undefined
      ));
      expect((await rows('fleet', 'jobs')).some((j) => j.values.reference === order.number), 'nobody rides to a table').toBe(false);
    });

    test('a visit booked in the salon app earns its commission', async () => {
      const salon = as('salon');
      const place = await add('salon', 'branches', { name: 'Main', opens: '00:00', closes: '23:59' });
      const level = await add('salon', 'levels', { name: 'Senior', rank: 2, commissionPercent: 10 });
      const staff = await add('salon', 'staff', { name: 'Asha', branch: place, level });
      const service = await add('salon', 'services', { name: 'Haircut', category: 'hair', minutes: 5, price: 500 });
      const day = new Date(Date.now() + 86_400_000).toISOString().slice(0, 10);
      const screen = JSON.stringify(await done('salon', 'GET', `/me/screens/book/${place}/${service}/${day}/${staff}`));
      const startsAt = /"startsAt":"([^"]+)"/.exec(screen)![1]!;
      const { id } = await done<{ id: string }>('salon', 'POST', '/me/appointments', { branch: place, service, staff, startsAt });
      expect((await app('salon', 'POST', '/me/appointments', { branch: place, service, staff, startsAt })).status, 'the time is gone').toBe(409);
      // They come today instead: a bill is for the day itself.
      await salon.must('POST', `/salon/appointments/${id}/move`, { startsAt: new Date(Date.now() + 60_000).toISOString() });
      for (const next of ['arrived', 'in-service']) await salon.must('POST', `/salon/appointments/${id}/status`, { status: next });
      await salon.must('POST', `/salon/appointments/${id}/checkout`, { payments: [{ amount: 500, method: 'cash' }] });
      const line = (await rows('salon', 'visits')).find((l) => l.values.appointment === id)!;
      expect(line.values.commission).toBe(50);
      await until('the visit is in the history', async () => (
        JSON.stringify(await done('customers', 'GET', '/me/screens/profile/history')).includes('500') ? true : undefined
      ));
    });

    test('an app outside and an AI app send deliveries with two drops', async () => {
      const developers = as('developers');
      const { secret } = await developers.must<{ secret: string }>('POST', '/keys', { name: 'Shop', scopes: ['write'] });
      const { webhook } = await developers.must<{ webhook: Row }>('POST', '/webhooks', { name: 'Shop', url: 'https://api.example.com/hooks', events: ['fleet.jobs.*'] });
      const stops = [
        { kind: 'pickup', name: 'Shop', address: '1 Hill Road', ...HERE },
        { kind: 'drop', name: 'Ida', phone: PHONE, ...HOME },
        { kind: 'drop', name: 'Ben', phone: '+919000000001', address: '3 Lake Road, 226001', lat: 26.864, lng: 80.95 },
      ];
      const send = async () => {
        const answer = await fetch(`${at.developers.url}/api/v1/incoming-events`, {
          method: 'POST', headers: { authorization: `Bearer ${secret}`, 'content-type': 'application/json' },
          body: JSON.stringify({ type: 'delivery.requested', reference: 'OUT-1', data: { reference: 'OUT-1', stops } }),
        });
        expect(answer.status, await answer.clone().text()).toBeLessThan(300);
      };
      await send();
      await send(); // asked twice, delivered once
      const { job: byAi } = await tool<{ job: Row }>('fleet', 'fleet_deliver', { org: A.slug, reason: 'A customer asked', reference: 'AI-1', stops });

      const ravi = as('fleet', people.member);
      for (const reference of ['OUT-1', 'AI-1']) {
        const job = await takeOffer(reference);
        await ravi.must('POST', `/fleet/ride/stops/${job.stops[0]!.id}`, { status: 'done' });
        for (const stop of job.stops.slice(1)) {
          await ravi.must('POST', `/fleet/ride/stops/${stop.id}`, { status: 'done', code: await codeOf(job.id, stop.id), receivedBy: 'x' });
        }
        expect(await status(job.id)).toBe('delivered');
      }
      expect((await rows('fleet', 'jobs')).filter((j) => j.values.reference === 'OUT-1')).toHaveLength(1);
      const seen = await tool<{ job: Row }>('fleet', 'fleet_job', { org: A.slug, id: byAi.id });
      expect(seen.job.values.status).toBe('delivered');
      await until('the webhook of the app outside has the end of it', async () => (
        (await rows('developers', 'webhook-deliveries')).some((d) => d.values.webhook === webhook.id && JSON.stringify(d).includes('delivered')) ? true : undefined
      ));
    });

    test('another organization sees nothing of all this', async () => {
      for (const [id, module] of [['customers', 'customers'], ['dine', 'orders'], ['salon', 'appointments'], ['fleet', 'jobs']] as const) {
        const south = as(id, people.stranger, B.slug);
        expect((await south.must<{ items: Row[] }>('GET', `/m/${module}`)).items, id).toHaveLength(0);
        expect((await as(id, people.stranger).call('GET', `/m/${module}`)).status, id).toBe(403);
      }
    });
  });
}
