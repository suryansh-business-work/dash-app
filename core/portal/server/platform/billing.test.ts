/** Paying a plan online, over HTTP against the real server, with a Stripe and a Razorpay of the test on this machine. */
import assert from 'node:assert/strict';
import { createHmac } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import test, { type TestContext } from 'node:test';
import { personOf, startMailServer, startPortal, type Person } from '../testing.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const KEYS = { PORTAL_STRIPE_SECRET_KEY: 'sk_test_1', PORTAL_STRIPE_WEBHOOK_SECRET: 'whsec_1', PORTAL_RAZORPAY_KEY_ID: 'rzp_1', PORTAL_RAZORPAY_KEY_SECRET: 'rzp_secret', PORTAL_RAZORPAY_WEBHOOK_SECRET: 'rzp_hook' };
const PLAN = { name: 'Start', description: '', interval: 'month', prices: [{ currency: 'USD', amount: '49' }, { currency: 'INR', amount: '3999' }], trialDays: 14, seats: 3, portals: ['crm'], aiMonthlyUsd: null, offered: true, version: 0 };
const now = () => Math.floor(Date.now() / 1000);
type Asked = { method: string; path: string; auth: string; body: string };

/** Both services in one: they remember subscriptions, and what they were asked. */
async function startServices(t: TestContext) {
  const subscriptions = new Map<string, Record<string, unknown>>();
  const asked: Asked[] = [];
  let down = false;
  const server = createServer(async (req, res) => {
    let body = '';
    for await (const chunk of req) body += chunk;
    const path = req.url ?? '';
    asked.push({ method: req.method ?? '', path, auth: String(req.headers.authorization ?? ''), body });
    const say = (status: number, value: unknown) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(JSON.stringify(value)); };
    if (down) return say(500, { error: { code: 'down' } });
    const id = /\/subscriptions\/(\w+)/.exec(path)?.[1];
    const found = id ? subscriptions.get(id) : undefined;
    if (path === '/v1/checkout/sessions') return say(200, { id: 'cs_1', url: 'https://checkout.example/cs_1' });
    if (path === '/v1/billing_portal/sessions') return say(200, { url: 'https://billing.example/p' });
    if (path === '/v1/plans') return say(200, { id: `plan_${asked.length}` });
    if (path === '/v1/subscriptions') return say(200, { id: 'sub_rzp', short_url: 'https://rzp.example/i/1' });
    if (!found) return say(404, { error: { code: 'missing' } });
    if (req.method === 'DELETE') Object.assign(found, { status: 'canceled' });
    else if (path.endsWith('/cancel')) Object.assign(found, JSON.parse(body).cancel_at_cycle_end ? {} : { status: 'cancelled' });
    else if (req.method === 'POST') Object.assign(found, { cancel_at_period_end: new URLSearchParams(body).get('cancel_at_period_end') === 'true' });
    return say(200, { id, ...found });
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => void server.close());
  return { url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, subscriptions, asked, setDown: (value: boolean) => { down = value; } };
}

test('without keys nothing can be paid, and no webhook is heard', async (t) => {
  const portal = await startPortal(t, 'payoff', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_STRIPE_SECRET_KEY: 'sk_test_1' });
  if (!portal) return;
  const { call } = portal;
  const root = personOf(await call('POST', '/api/auth/signup', { body: { name: 'Root', email: ROOT, password: PASSWORD } }));
  await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Acme', slug: 'acme' } });
  assert.deepEqual((await call('GET', '/api/platform/orgs/acme/plan', { as: root })).body.services, [], 'a key without the secret of the webhook is not enough');
  assert.equal((await call('POST', '/api/platform/orgs/acme/plan/checkout', { as: root, body: { plan: 'x', currency: 'USD', provider: 'stripe' } })).status, 409);
  assert.equal((await call('POST', '/api/pay/stripe', { body: {} })).status, 404);
});

test('a company pays its plan online', async (t) => {
  const mail = await startMailServer(t);
  const services = await startServices(t);
  const portal = await startPortal(t, 'pay', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_SMTP_URL: mail.url, ...KEYS, PORTAL_STRIPE_API: services.url, PORTAL_RAZORPAY_API: services.url });
  if (!portal) return;
  const { call, db, url } = portal;
  const org = '/api/platform/orgs/acme';
  const root = personOf(await call('POST', '/api/auth/signup', { body: { name: 'Root', email: ROOT, password: PASSWORD } }));
  await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Acme', slug: 'acme' } });
  const join = async (email: string, role: string): Promise<Person> => {
    await call('PUT', `${org}/members`, { as: root, body: { email, role, portals: role === 'member' ? ['crm'] : [] } });
    return personOf(await call('POST', '/api/auth/signup', { body: { name: 'P', email, password: PASSWORD } }));
  };
  const [olu, asha] = [await join('olu@acme.com', 'owner'), await join('asha@acme.com', 'member')];
  const makePlan = async (more: object = {}) => (await call('POST', '/api/platform/plans', { as: root, body: { ...PLAN, ...more } })).body.id as string;
  const [start, pro, small] = [await makePlan(), await makePlan({ name: 'Pro', seats: null, portals: null }), await makePlan({ name: 'Solo', seats: 1 })];
  const view = async () => (await call('GET', `${org}/plan`, { as: olu })).body;
  const checkout = (plan: string, provider = 'stripe', currency = 'USD', as = olu) => call('POST', `${org}/plan/checkout`, { as, body: { plan, provider, currency } });
  const lastRef = async () => String((await db.collection('platformCheckouts').find().sort({ createdAt: -1 }).limit(1).toArray())[0]?._id);

  /** A webhook, without the header our own pages send, exactly as these bytes. */
  const post = (service: string, body: string, headers: Record<string, string>) => fetch(`${url}/api/pay/${service}`, { method: 'POST', headers: { 'content-type': 'application/json', ...headers }, body });
  const stripeSign = (body: string, time = now(), secret = KEYS.PORTAL_STRIPE_WEBHOOK_SECRET) => `t=${time},v1=${createHmac('sha256', secret).update(`${time}.${body}`).digest('hex')}`;
  let events = 0;
  const stripeEvent = (type: string, object: object, id = `evt_${(events += 1)}`) => JSON.stringify({ id, type, created: now(), data: { object } });
  const fromStripe = async (type: string, object: object) => {
    const body = stripeEvent(type, object);
    return (await post('stripe', body, { 'stripe-signature': stripeSign(body) })).status;
  };
  const until = now() + 30 * 86_400;

  await t.test('who may, for what: owners and admins, offered plans with that price and room for everybody', async () => {
    assert.deepEqual((await view()).services, [{ id: 'stripe', name: 'Stripe' }, { id: 'razorpay', name: 'Razorpay' }]);
    assert.equal((await checkout(start, 'stripe', 'USD', asha)).status, 403);
    assert.match((await checkout(small)).body.error, /^plan: Solo is for 1 people and you have 2/);
    assert.match((await checkout(start, 'stripe', 'EUR')).body.error, /cannot be paid online in this currency/);
    assert.equal((await checkout('f'.repeat(24))).status, 404);
    assert.equal(services.asked.length, 0);
  });

  let ref = '';
  await t.test('Stripe: its page with our price, and nothing changes until it is paid', async () => {
    const reply = await checkout(start);
    assert.deepEqual([reply.status, reply.body], [200, { url: 'https://checkout.example/cs_1' }]);
    ref = await lastRef();
    const { auth, body } = services.asked.at(-1)!;
    const form = Object.fromEntries(new URLSearchParams(body));
    assert.equal(auth, 'Bearer sk_test_1');
    assert.deepEqual([form.mode, form['line_items[0][price_data][unit_amount]'], form['line_items[0][price_data][currency]'], form['line_items[0][price_data][recurring][interval]']], ['subscription', '4900', 'usd', 'month']);
    assert.deepEqual([form['subscription_data[metadata][ref]'], form.success_url], [ref, 'https://app.example.com/my-organizations/acme/plan?paid=1']);
    assert.equal((await view()).subscription, null);
  });

  await t.test('a webhook with a wrong, missing or old signature, or changed after signing, is refused', async () => {
    services.subscriptions.set('sub_1', { status: 'active', metadata: { ref }, customer: 'cus_1', current_period_end: until });
    const body = stripeEvent('checkout.session.completed', { id: 'cs_1', subscription: 'sub_1' }, 'evt_x');
    const tries: Array<[string, string]> = [[body, ''], [body, 't=1,v1=00'], [body, stripeSign(body, now(), 'whsec_other')], [body, stripeSign(body, now() - 3600)], [`${body} `, stripeSign(body)]];
    for (const [sent, signature] of tries) assert.equal((await post('stripe', sent, signature ? { 'stripe-signature': signature } : {})).status, 400);
    assert.equal((await post('razorpay', body, { 'x-razorpay-signature': stripeSign(body) })).status, 400);
    assert.equal(await db.collection('platformPayEvents').countDocuments(), 0);
    assert.equal((await view()).subscription, null);
  });

  await t.test('paid: the plan starts, and the same webhook again changes nothing', async () => {
    const body = stripeEvent('invoice.paid', { id: 'in_1', subscription: 'sub_1', amount_paid: 4900, currency: 'usd', hosted_invoice_url: 'https://invoice.example/1' });
    for (let i = 0; i < 2; i++) assert.equal((await post('stripe', body, { 'stripe-signature': stripeSign(body) })).status, 200);
    assert.equal(await fromStripe('checkout.session.completed', { id: 'cs_1', subscription: 'sub_1' }), 200);
    const { subscription, payments, version } = await view();
    assert.deepEqual([subscription.name, subscription.status, subscription.endsAt], ['Start', 'active', null]);
    assert.deepEqual(subscription.online, { provider: 'stripe', currency: 'USD', amount: 4900, interval: 'month', cancelling: false });
    assert.deepEqual(payments.map(({ id, amount, currency, paid, url: page }: Record<string, unknown>) => [id, amount, currency, paid, page]), [['stripe:in_1', 4900, 'USD', true, 'https://invoice.example/1']]);
    assert.equal(version, 2, 'one change');
    assert.equal((await checkout(start)).status, 409, 'it is paid already');
    assert.equal((await call('GET', '/api/platform/me', { as: olu })).body.orgs[0].portals.length, 2);
  });

  await t.test('the subscription of somebody else on the same account is not ours', async () => {
    services.subscriptions.set('sub_other', { status: 'active', metadata: {}, current_period_end: until });
    assert.equal(await fromStripe('customer.subscription.updated', { id: 'sub_other' }), 200);
    assert.equal(await fromStripe('charge.refunded', { id: 'ch_1' }), 200);
    assert.equal((await db.collection('platformPayEvents').find({ outcome: 'ignored' }).toArray()).length, 2);
  });

  await t.test('while the service does not answer, the webhook is asked for again and then counts', async () => {
    Object.assign(services.subscriptions.get('sub_1')!, { status: 'past_due' });
    const body = stripeEvent('invoice.payment_failed', { id: 'in_2', subscription: 'sub_1', amount_due: 4900, currency: 'usd' });
    const send = async () => (await post('stripe', body, { 'stripe-signature': stripeSign(body) })).status;
    services.setDown(true);
    assert.equal(await send(), 502);
    services.setDown(false);
    assert.equal(await send(), 200);
    const { subscription, payments } = await view();
    assert.equal(subscription.status, 'pastDue');
    assert.ok(Math.abs(subscription.endsAt - Date.now() - 14 * 86_400_000) < 60_000);
    assert.deepEqual([payments[0].id, payments[0].paid], ['stripe:in_2', false]);
    const told = await mail.next();
    assert.deepEqual([told.to, told.subject], ['olu@acme.com', 'A payment for Acme did not go through']);
    // Another failed try does not give more days, and no second mail.
    assert.equal(await fromStripe('invoice.payment_failed', { id: 'in_2', subscription: 'sub_1', amount_due: 4900, currency: 'usd' }), 200);
    assert.equal((await view()).subscription.endsAt, subscription.endsAt);
    assert.equal(mail.mails.length, 1);
    Object.assign(services.subscriptions.get('sub_1')!, { status: 'active' });
    assert.equal(await fromStripe('invoice.paid', { id: 'in_2', subscription: 'sub_1', amount_paid: 4900, currency: 'usd' }), 200);
    const fixed = await view();
    assert.deepEqual([fixed.subscription.status, fixed.subscription.endsAt, fixed.payments[0].paid], ['active', null, true]);
  });

  await t.test('what would leave it charged for nothing is refused, and the card is changed at the service', async () => {
    const { version } = await view();
    assert.equal((await call('PUT', `${org}/plan`, { as: root, body: { plan: '', trial: false, lastDay: '', version } })).status, 409);
    assert.equal((await call('DELETE', org, { as: root, body: { confirmName: 'Acme' } })).status, 409);
    assert.deepEqual((await call('POST', `${org}/plan/manage`, { as: olu })).body, { url: 'https://billing.example/p' });
    assert.equal(new URLSearchParams(services.asked.at(-1)?.body).get('customer'), 'cus_1');
    for (const action of ['manage', 'cancel']) assert.equal((await call('POST', `${org}/plan/${action}`, { as: asha })).status, 403);
  });

  await t.test('Razorpay: another plan, which ends the first one at once; late news of the first changes nothing', async () => {
    const reply = await checkout(pro, 'razorpay', 'INR');
    assert.deepEqual([reply.status, reply.body.url], [200, 'https://rzp.example/i/1'], JSON.stringify(reply.body));
    const [plan, subscription] = services.asked.slice(-2).map(({ path, auth, body }) => ({ path, auth, body: JSON.parse(body) }));
    assert.deepEqual(plan, { path: '/v1/plans', auth: `Basic ${Buffer.from('rzp_1:rzp_secret').toString('base64')}`, body: { period: 'monthly', interval: 1, item: { name: 'DashApp Pro', amount: 399900, currency: 'INR' } } });
    assert.equal(subscription?.body.notes.org, 'acme');
    const again = services.asked.length;
    await checkout(pro, 'razorpay', 'INR');
    assert.deepEqual(services.asked.slice(again).map(({ path }) => path), ['/v1/subscriptions'], 'the price is made there once');
    services.subscriptions.set('sub_rzp', { status: 'active', notes: { ref: await lastRef() }, current_end: until, short_url: 'https://rzp.example/i/1' });
    const body = JSON.stringify({ event: 'subscription.charged', created_at: now(), payload: { subscription: { entity: { id: 'sub_rzp' } }, payment: { entity: { id: 'pay_1', amount: 399900, currency: 'INR', card: { last4: '4242' } } } } });
    const signature = createHmac('sha256', KEYS.PORTAL_RAZORPAY_WEBHOOK_SECRET).update(body).digest('hex');
    for (const id of ['a', 'b']) assert.equal((await post('razorpay', body, { 'x-razorpay-signature': signature, 'x-razorpay-event-id': id })).status, 200);
    const { subscription: got, payments } = await view();
    assert.deepEqual([got.name, got.online.provider, got.seats, payments.filter((p: { id: string }) => p.id === 'razorpay:pay_1').length], ['Pro', 'razorpay', null, 1]);
    assert.equal(services.subscriptions.get('sub_1')?.status, 'canceled', 'nobody pays twice');
    assert.equal(await fromStripe('customer.subscription.deleted', { id: 'sub_1' }), 200);
    assert.equal((await view()).subscription.name, 'Pro');
    const kept = JSON.stringify([await db.collection('platformPayEvents').find().toArray(), await db.collection('platformPayments').find().toArray()]);
    assert.ok(!kept.includes('4242'), 'nothing of a card is kept');
  });

  await t.test('cancelled: open to the end of what is paid, and then closed', async () => {
    const cancelled = (await call('POST', `${org}/plan/cancel`, { as: olu })).body.subscription;
    assert.deepEqual([cancelled.status, cancelled.endsAt, cancelled.online.cancelling], ['cancelled', until * 1000, true]);
    assert.equal((await call('POST', `${org}/plan/cancel`, { as: olu })).status, 409);
    assert.ok((await call('GET', '/api/platform/me', { as: olu })).body.orgs[0].portals.length > 2, 'still open');
    Object.assign(services.subscriptions.get('sub_rzp')!, { status: 'cancelled' });
    const body = JSON.stringify({ event: 'subscription.cancelled', created_at: now(), payload: { subscription: { entity: { id: 'sub_rzp' } } } });
    assert.equal((await post('razorpay', body, { 'x-razorpay-signature': createHmac('sha256', KEYS.PORTAL_RAZORPAY_WEBHOOK_SECRET).update(body).digest('hex') })).status, 200);
    assert.deepEqual((await call('GET', '/api/platform/me', { as: olu })).body.orgs[0].portals, []);
    const lines = ((await call('GET', `${org}/history`, { as: root })).body as Array<{ what: string }>).map((line) => line.what).join('\n');
    for (const line of ['Pays online for the Start plan', 'A payment for the Start plan is late', 'The payment for the Start plan is in order again', 'Pays online for the Pro plan', 'Cancelled the online payment for the Pro plan', 'The online payment for the Pro plan ended']) assert.ok(lines.includes(line), `${line} in ${lines}`);
  });

  await t.test('a payment for an organization that was deleted meanwhile is ended, not kept', async () => {
    assert.equal((await checkout(start)).status, 200);
    const late = await lastRef();
    assert.equal((await call('DELETE', org, { as: root, body: { confirmName: 'Acme' } })).status, 200);
    await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Another', slug: 'acme' } });
    services.subscriptions.set('sub_9', { status: 'active', metadata: { ref: late }, items: { data: [{ current_period_end: until }] } });
    assert.equal(await fromStripe('invoice.paid', { id: 'in_9', parent: { subscription_details: { subscription: 'sub_9' } }, amount_paid: 4900, currency: 'usd' }), 200);
    assert.equal(services.subscriptions.get('sub_9')?.status, 'canceled');
    const fresh = (await call('GET', `${org}/plan`, { as: root })).body;
    assert.deepEqual([fresh.subscription, fresh.payments.filter((p: { id: string }) => p.id !== 'stripe:in_9')], [null, []]);
  });
});
