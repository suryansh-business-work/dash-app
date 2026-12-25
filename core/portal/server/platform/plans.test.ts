/** Plans and what they limit, over HTTP against the real server. The portals' side is tested with the engine (it.rs). */
import assert from 'node:assert/strict';
import test from 'node:test';
import { personOf, startPortal, type Person } from '../testing.ts';
import { ended, minorUnits, openedBy, priceText, typedPrice, type Subscription } from './planRules.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const START = { name: 'Start', description: 'For small teams', interval: 'month', prices: [{ currency: 'USD', amount: '49' }, { currency: 'INR', amount: '3999.50' }], trialDays: 14, seats: 3, portals: ['crm'], aiMonthlyUsd: 5, offered: true, version: 0 };

test('prices in minor units, and what a plan opens', () => {
  assert.deepEqual(['49', '49.5', ' 49.05 ', '0', '49.005', '-1', '1e3', '', '4,900'].map((typed) => minorUnits('USD', typed)), [4900, 4950, 4905, 0, null, null, null, null, null]);
  assert.deepEqual([minorUnits('JPY', '4900'), minorUnits('JPY', '49.5')], [4900, null]);
  assert.deepEqual([typedPrice({ currency: 'USD', amount: 4905 }), typedPrice({ currency: 'JPY', amount: 4900 })], ['49.05', '4900']);
  assert.equal(priceText({ currency: 'USD', amount: 4900 }, 'month'), '$49.00 a month');
  const plan = (portals: string[] | null, endsAt: Date | null): Subscription => ({ plan: 'p', name: 'P', status: 'active', startedAt: new Date(0), endsAt, limits: { seats: null, portals, aiMonthlyUsd: null } });
  assert.deepEqual(openedBy(null, ['crm', 'hr']), ['crm', 'hr']);
  assert.deepEqual(openedBy(plan(null, null), ['crm', 'hr']), ['crm', 'hr']);
  assert.deepEqual(openedBy(plan(['crm'], new Date(20)), ['crm', 'hr'], 10), ['crm']);
  assert.deepEqual(openedBy(plan(['crm'], new Date(20)), ['crm', 'hr'], 20), []);
  assert.deepEqual([ended(null), ended(plan(null, null)), ended(plan(null, new Date(20)), 19)], [false, false, false]);
});

test('plans: making them, giving them, and their limits', async (t) => {
  const portal = await startPortal(t, 'plans', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_AMQP_URL: 'amqp://127.0.0.1:1' });
  if (!portal) return;
  const { call, db } = portal;
  const signUp = async (name: string, email: string) => personOf(await call('POST', '/api/auth/signup', { body: { name, email, password: PASSWORD } }));
  const root = await signUp('Root', ROOT);
  const org = '/api/platform/orgs/acme';
  await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Acme', slug: 'acme' } });
  const member = (email: string, role = 'member', portals = ['crm']) => call('PUT', `${org}/members`, { as: root, body: { email, role, portals: role === 'member' ? portals : [] } });
  await member('olu@acme.com', 'owner');
  await member('asha@acme.com', 'member', ['crm', 'hr']);
  const [olu, asha] = [await signUp('Olu', 'olu@acme.com'), await signUp('Asha', 'asha@acme.com')];
  const told = async () => {
    const [last] = await db.collection<{ body: string }>('platformOutbox').find({ routingKey: 'superadmin.org.upserted' }).sort({ createdAt: -1 }).limit(1).toArray();
    return JSON.parse(last?.body ?? '{}').data;
  };
  const version = async () => (await call('GET', org, { as: root })).body.version as number;
  const give = async (body: object) => call('PUT', `${org}/plan`, { as: root, body: { plan: '', trial: false, lastDay: '', version: await version(), ...body } });
  const opens = async (as: Person) => (await call('GET', '/api/platform/me', { as })).body.orgs[0];
  let id = '';

  await t.test('only super-admins make plans, and prices are kept in minor units', async () => {
    for (const [method, url] of [['GET', '/api/platform/plans'], ['POST', '/api/platform/plans'], ['PUT', `${org}/plan`]] as const) {
      assert.equal((await call(method, url, { as: olu, ...(method === 'GET' ? {} : { body: START }) })).status, 403, url);
    }
    const made = await call('POST', '/api/platform/plans', { as: root, body: START });
    assert.equal(made.status, 200, JSON.stringify(made.body));
    id = made.body.id;
    assert.deepEqual(made.body.prices, [{ currency: 'USD', amount: 4900 }, { currency: 'INR', amount: 399950 }]);
    assert.deepEqual(made.body.portals, ['admin', 'crm'], 'the Admin portal is always in it');
    for (const [wrong, field] of [[{ prices: [{ currency: 'JPY', amount: '1.5' }] }, 'prices.0.amount'], [{ portals: ['nowhere'] }, 'portals'], [{ seats: 0 }, 'seats']] as const) {
      const reply = await call('POST', '/api/platform/plans', { as: root, body: { ...START, ...wrong } });
      assert.equal(reply.status, 400);
      assert.ok(reply.body.error.startsWith(`${field}: `), reply.body.error);
    }
  });

  await t.test('without a plan nothing is limited', async () => {
    assert.equal((await told()).plan, null);
    assert.ok((await opens(olu)).portals.length > 5);
    assert.equal((await opens(olu)).plan, null);
    const view = (await call('GET', `${org}/plan`, { as: olu })).body;
    assert.deepEqual([view.subscription, view.people, view.plans.length], [null, 2, 1]);
    assert.equal((await call('GET', `${org}/plan`, { as: asha })).status, 403);
  });

  await t.test('a plan given by hand is told to the portals, and narrows what opens', async () => {
    const reply = await give({ plan: id });
    assert.equal(reply.status, 200, JSON.stringify(reply.body));
    assert.deepEqual([reply.body.subscription.name, reply.body.subscription.status, reply.body.subscription.endsAt], ['Start', 'active', null]);
    assert.deepEqual((await told()).plan, { name: 'Start', portals: ['admin', 'crm'], endsAt: null, aiMonthlyUsd: 5 });
    const ids = async (as: Person) => (await opens(as)).portals.map((p: { id: string }) => p.id).sort();
    assert.deepEqual(await ids(olu), ['admin', 'crm']);
    assert.deepEqual(await ids(asha), ['crm']);
    assert.equal((await give({ plan: id, version: 1 })).status, 409, 'somebody else changed it first');
  });

  await t.test('people and portals: what the plan does not have is refused with a way out, and what was there stays', async () => {
    assert.match((await member('jo@acme.com', 'member', ['crm', 'hr'])).body.error, /^portals: Not in the Start plan: hr\. /);
    assert.equal((await member('jo@acme.com')).status, 200, 'the third of three');
    const full = await call('POST', `${org}/access`, { as: root, body: { name: 'Kim', email: 'kim@acme.com', role: 'admin', sendEmail: false } });
    assert.deepEqual([full.status, full.body.error], [409, 'email: The Start plan is for 3 people, and all places are taken. Remove someone or change the plan.']);
    assert.equal(await db.collection('users').countDocuments({ email: 'kim@acme.com' }), 0, 'and no account was made');
    assert.equal((await member('asha@acme.com', 'member', ['hr', 'crm'])).status, 200, 'the ones who are there can be changed, with what they had');
    assert.equal((await member('asha@acme.com', 'admin')).status, 200);
    const moved = await call('PUT', '/api/profile/email', { as: asha, body: { email: 'asha.k@acme.com', currentPassword: PASSWORD } });
    assert.equal(moved.status, 200, `a new address takes no second place: ${JSON.stringify(moved.body)}`);
    await call('DELETE', `${org}/members/jo@acme.com`, { as: root });
    assert.equal((await member('kim@acme.com')).status, 200, 'a place is free again');
  });

  await t.test('a changed plan reaches the organizations that have it', async () => {
    const reply = await call('PUT', `/api/platform/plans/${id}`, { as: root, body: { ...START, name: 'Start 2', portals: null, seats: null, offered: false, version: 1 } });
    assert.equal(reply.status, 200, JSON.stringify(reply.body));
    assert.deepEqual((await told()).plan, { name: 'Start 2', portals: null, endsAt: null, aiMonthlyUsd: 5 });
    assert.equal((await call('PUT', `/api/platform/plans/${id}`, { as: root, body: { ...START, version: 1 } })).status, 409);
    const row = (await call('GET', '/api/platform/plans', { as: root })).body[0];
    assert.deepEqual([row.organizations, row.name], [1, 'Start 2']);
    assert.equal((await call('DELETE', `/api/platform/plans/${id}`, { as: root })).status, 409, 'someone has it');
    assert.deepEqual((await call('GET', `${org}/plan`, { as: olu })).body.plans, [], 'not offered');
  });

  await t.test('a trial ends by itself, and then nothing opens but for super-admins', async () => {
    const trial = (await give({ plan: id, trial: true })).body.subscription;
    assert.equal(trial.status, 'trial');
    assert.ok(Math.abs(trial.endsAt - Date.now() - 14 * 86_400_000) < 60_000);
    assert.match((await give({ plan: id, lastDay: '2020-01-01' })).body.error, /^lastDay: /);
    await db.collection('platformOrgs').updateOne({ slug: { $exists: false }, name: 'Acme' }, { $set: { 'subscription.endsAt': new Date(Date.now() - 1000) } });
    const mine = await opens(olu);
    assert.deepEqual([mine.portals, mine.plan.ended], [[], true]);
    assert.ok((await opens(root)).portals.length > 5);
  });

  await t.test('taking it off lifts every limit, and the history says all of it', async () => {
    assert.equal((await give({})).body.subscription, null);
    assert.equal((await told()).plan, null);
    assert.equal((await call('DELETE', `/api/platform/plans/${id}`, { as: root })).status, 200);
    const lines = ((await call('GET', `${org}/history`, { as: root })).body as Array<{ what: string }>).map((line) => line.what);
    for (const line of ['Given the Start plan', 'The Start 2 plan changed what it allows', 'Took off the Start 2 plan: no limits']) assert.ok(lines.includes(line), `${line} in ${lines.join('\n')}`);
  });
});
