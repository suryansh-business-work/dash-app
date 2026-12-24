/**
 * The three flows of tests/together.spec.ts again, now by an owner who asks an AI app: every step of the team is an MCP
 * tool. What a guest, a rider or an outside system does has no tool, because they have no DashApp sign-in or work at the
 * door with their own app; each test says which steps are theirs and takes the ordinary route for them.
 */
import { expect, test } from '@playwright/test';
import { people } from '../people.ts';
import { jobOf, HERE, HOME, PHONE, STOPS, today, tomorrow, until, type Job, type Row, type Together, type Values } from './portals.ts';

const reason = 'The owner asked for it';

export function mcpTests({ as, done, bring, status, tool }: Together): void {
  const write = <T = Values>(...[id, name, args]: Parameters<typeof tool>) => tool<T>(id, name, { ...args, reason });
  const make = async (id: Parameters<typeof tool>[0], module: string, values: Values) => (await write<Row>(id, 'create_record', { module, values })).id;

  /** The kitchen makes an order: every ticket of it is started, then ready. */
  async function cook(branch: string, order: string): Promise<void> {
    const { tickets } = await tool<{ tickets: Row[] }>('dine', 'dine_kitchen', { branch });
    const mine = tickets.filter((t) => t.values.order === order);
    expect(mine).toHaveLength(1);
    for (let step = 0; step < 2; step += 1) await write('dine', 'dine_ticket_on', { id: mine[0]!.id });
  }

  /** The team gives the delivery of `reference` to Ravi, whose app was already asked about it; it is then his. */
  async function giveToRavi(reference: string): Promise<Job> {
    type Board = { live: Row[]; riders: { id: string; name: string }[] };
    const { job, rider } = await until(`an offered job for ${reference}`, async () => {
      const { live, riders } = await tool<Board>('fleet', 'fleet_board');
      const found = live.find((j) => j.values.reference === reference && j.values.status === 'offered');
      return found && { job: found, rider: riders.find((r) => r.name === 'Ravi Iyer')! };
    });
    await write('fleet', 'fleet_assign', { id: job.id, rider: rider.id });
    return jobOf(job.id, (await tool<{ stops: Row[] }>('fleet', 'fleet_job', { id: job.id })).stops);
  }

  // By the ordinary route: the guest orders (from the table's QR, then in the app), and the rider picks up and gives the
  // food out for the code the customer was sent.
  test('MCP: a QR order is served and paid, and a delivery reaches the door', async () => {
    const branch = await make('dine', 'branches', { name: 'Terrace', city: 'Lucknow', address: '1 Hill Road', ...HERE, opens: '00:00', closes: '23:59', takes: ['dine-in', 'delivery'], minutes: 20 });
    const dish = await make('dine', 'dishes', { name: 'Soup', category: 'mains', price: 200, diet: 'veg', station: 'kitchen' });
    const table = await make('dine', 'tables', { name: 'M1', branch, seats: 4, status: 'free' });
    const lines = [{ dish, quantity: 1 }];
    const floor = async () => (await tool<{ tables: { id: string; code: string; status: string }[] }>('dine', 'dine_tables', { branch })).tables.find((t) => t.id === table)!;

    const eaten = await done<{ id: string; number: string }>('dine', 'POST', `/table/${(await floor()).code}/orders`, { guestName: 'Ida', guestPhone: PHONE, lines }, '');
    expect((await tool<{ open: Row[] }>('dine', 'dine_orders', { branch })).open.map((o) => o.id)).toEqual([eaten.id]);
    await write('dine', 'dine_accept_order', { id: eaten.id });
    await cook(branch, eaten.id);
    await write('dine', 'dine_order_status', { id: eaten.id, with: { status: 'served' } });
    const pay = async (id: string) => {
      const { order } = await tool<{ order: Row }>('dine', 'dine_order', { id });
      return (await write<Row>('dine', 'dine_pay', { id, with: { amount: order.values.due, method: 'upi' } })).values;
    };
    expect(await pay(eaten.id)).toMatchObject({ status: 'completed', due: 0 });
    expect((await floor()).status).toBe('cleaning');
    await write('dine', 'dine_table_status', { id: table, status: 'free' });
    expect((await floor()).status).toBe('free');

    const sent = await done<{ id: string; number: string }>('dine', 'POST', '/orders', { kind: 'delivery', branch, ...HOME, lines });
    await write('dine', 'dine_accept_order', { id: sent.id });
    await cook(branch, sent.id);
    expect(await pay(sent.id)).toMatchObject({ status: 'ready', due: 0 });
    const job = await giveToRavi(sent.number);
    await bring(job);
    expect(await status(job.id)).toBe('delivered');
    await until('the order is done', async () => (
      (await tool<{ order: Row }>('dine', 'dine_order', { id: sent.id })).order.values.status === 'completed' ? true : undefined
    ));
    await until('both are on the timeline of the customer', async () => {
      const page = await tool<{ customer: Row; activity: Row[] }>('customers', 'customers_find', { phone: PHONE });
      const told = JSON.stringify(page.activity.filter((a) => a.values.counted));
      return told.includes(eaten.number) && told.includes(sent.number) ? true : undefined;
    });
  });

  // Every step is the team's: the client books by phone.
  test('MCP: a salon visit is booked, billed and earns its commission', async () => {
    const branch = await make('salon', 'branches', { name: 'Side', opens: '00:00', closes: '23:59' });
    const level = await make('salon', 'levels', { name: 'Expert', rank: 3, commissionPercent: 20 });
    const staff = await make('salon', 'staff', { name: 'Kabir', email: 'kabir@north.example', branch, level });
    const service = await make('salon', 'services', { name: 'Shave', category: 'hair', minutes: 5, price: 300 });
    const services = [{ service, staff }];
    const free = await tool<{ times: { startsAt: string }[] }>('salon', 'salon_free_times', { branch, day: tomorrow(), services });
    type Page = { appointment: Row; lines: { id: string }[]; payments: unknown[] };
    const { appointment } = await write<Page>('salon', 'salon_book', { newClient: { name: 'Ida Moe', phone: PHONE }, branch, startsAt: free.times[0]!.startsAt, services });
    const { id } = appointment;
    // They come today instead: a bill is for the day itself.
    await write('salon', 'salon_move', { id, with: { startsAt: new Date(Date.now() + 60_000).toISOString() } });
    for (const next of ['arrived', 'in-service']) await write('salon', 'salon_set_status', { id, with: { status: next } });
    expect(await tool('salon', 'salon_quote', { id, with: { tip: 20 } })).toMatchObject({ subtotal: 300, total: 320 });
    const bill = await write<Page>('salon', 'salon_checkout', { id, with: { tip: 20, payments: [{ amount: 320, method: 'cash' }] } });
    expect(bill.appointment.values).toMatchObject({ status: 'done', payment: 'paid', due: 0 });

    const sheets = await write<{ items: Row[] }>('salon', 'salon_run_commission', { from: today(), until: tomorrow() });
    const sheet = sheets.items.find((s) => s.values.staff === staff)!;
    expect(sheet.values).toMatchObject({ status: 'draft', amount: 60, tips: 20, net: 80 });
    expect((await write<Row>('salon', 'salon_approve_commission', { id: sheet.id, confirm: true })).values.status).toBe('approved');
    await until('the visit is on the timeline of the customer', async () => {
      const page = await tool<{ activity: Row[] }>('customers', 'customers_find', { phone: PHONE });
      return page.activity.some((a) => a.values.portal === 'salon' && a.values.amount === 320) ? true : undefined;
    });
  });

  // By the ordinary route: a person makes the key and the webhook on their pages, since a secret is never shown to an AI
  // app; the outside system asks with its key; the rider brings the goods.
  test('MCP: the team follows an outside system\'s job with two drops', async () => {
    const developers = as('developers');
    const { secret } = await developers.must<{ secret: string }>('POST', '/keys', { name: 'Florist', scopes: ['write'] });
    const { webhook } = await developers.must<{ webhook: Row }>('POST', '/webhooks', { name: 'Florist', url: 'https://api.example.com/florist', events: ['fleet.jobs.*'] });
    const { base } = await tool<{ base: string }>('developers', 'get_api_reference');
    const answer = await fetch(`${base}/incoming-events`, {
      method: 'POST', headers: { authorization: `Bearer ${secret}`, 'content-type': 'application/json' },
      body: JSON.stringify({ type: 'delivery.requested', reference: 'OUT-2', data: { reference: 'OUT-2', stops: STOPS } }),
    });
    expect(answer.status, await answer.clone().text()).toBeLessThan(300);

    const job = await giveToRavi('OUT-2');
    expect(job.stops.map((s) => s.kind)).toEqual(['pickup', 'drop', 'drop']);
    expect(JSON.stringify(await tool('fleet', 'fleet_job', { id: job.id })), 'an AI app reads no code').not.toContain('"code"');
    await bring(job);
    expect(await tool('fleet', 'fleet_track', { id: job.id })).toMatchObject({ status: 'delivered', left: 0 });
    await until('the webhook has the end of it', async () => {
      const { items } = await tool<{ items: Values[] }>('developers', 'list_webhook_deliveries', { webhook: webhook.id });
      return JSON.stringify(items).includes('fleet.jobs.updated') ? true : undefined;
    });
    const hooks = await tool<{ items: { name: string }[] }>('developers', 'list_webhooks');
    expect(hooks.items.map((h) => h.name)).toContain('Florist');
    // Settling pays Ravi what these jobs earned him.
    const { riders } = await tool<{ riders: { id: string; name: string; cash: number }[] }>('fleet', 'fleet_board');
    const ravi = riders.find((r) => r.name === people.member.name)!;
    const paid = await write<Row>('fleet', 'fleet_settle', { rider: ravi.id, cashIn: ravi.cash, confirm: true });
    expect(Number(paid.values.earned)).toBeGreaterThan(0);
  });
}
