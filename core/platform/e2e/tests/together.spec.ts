/**
 * Several portals at once, each with its own server and database, joined only by events, as in production: what one
 * portal does shows in the next. It needs RabbitMQ (`TEST_AMQP_URL`) and the portals below, built. It runs
 * by itself (`E2E_TOGETHER=1`): two servers of one portal would share its queue.
 */
import { expect, test } from '@playwright/test';
import { B, people } from '../src/people.ts';
import { portalIds } from '../src/portals.ts';
import { AMQP_URL } from '../src/server.ts';
import { isolationTests } from '../src/together/isolation.ts';
import { mcpTests } from '../src/together/mcp.ts';
import { HERE, HOME, PHONE, PORTALS, STOPS, together, tomorrow, until, type Row, type Values } from '../src/together/portals.ts';

if (process.env.E2E_TOGETHER && AMQP_URL && PORTALS.every((id) => portalIds().includes(id))) {
  test.describe.serial('portals together', { tag: '@fleet' }, () => {
    const all = together();
    const { at, guest, start, as, add, rows, app, done, signIn, takeOffer, codeOf, bring, status, tool } = all;
    let branch = '';
    let dish = '';

    test.beforeAll(async () => {
      test.setTimeout(180_000);
      await start();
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
      guest.session = await signIn(PHONE, 'Ida Moe');
      for (const id of ['dine', 'salon'] as const) {
        await until(`${id} knows the sign-in`, async () => ((await app(id, 'GET', '/me/screens/home')).status === 200 ? true : undefined));
        expect((await app(id, 'GET', '/me/screens/home', undefined, guest.session, B.slug)).status).toBe(401);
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
      const screen = JSON.stringify(await done('salon', 'GET', `/me/screens/book/${place}/${service}/${tomorrow()}/${staff}`));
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
      const send = async () => {
        const answer = await fetch(`${at.developers.url}/api/v1/incoming-events`, {
          method: 'POST', headers: { authorization: `Bearer ${secret}`, 'content-type': 'application/json' },
          body: JSON.stringify({ type: 'delivery.requested', reference: 'OUT-1', data: { reference: 'OUT-1', stops: STOPS } }),
        });
        expect(answer.status, await answer.clone().text()).toBeLessThan(300);
      };
      await send();
      await send(); // asked twice, delivered once
      const { job: byAi } = await tool<{ job: Row }>('fleet', 'fleet_deliver', { reason: 'A customer asked', reference: 'AI-1', stops: STOPS });

      for (const reference of ['OUT-1', 'AI-1']) {
        const job = await takeOffer(reference);
        await bring(job);
        expect(await status(job.id)).toBe('delivered');
      }
      expect((await rows('fleet', 'jobs')).filter((j) => j.values.reference === 'OUT-1')).toHaveLength(1);
      const seen = await tool<{ job: Row }>('fleet', 'fleet_job', { id: byAi.id });
      expect(seen.job.values.status).toBe('delivered');
      await until('the webhook of the app outside has the end of it', async () => (
        (await rows('developers', 'webhook-deliveries')).some((d) => d.values.webhook === webhook.id && JSON.stringify(d).includes('delivered')) ? true : undefined
      ));
    });

    mcpTests(all);
    isolationTests(all);
  });
}
