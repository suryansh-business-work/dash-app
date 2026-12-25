/** The figures of the platform, over HTTP against the real server. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { personOf, startPortal } from '../testing.ts';
import { lastMonths, stateOf } from './growth.ts';
import type { Subscription } from './planRules.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';

test('the last 12 months, over the end of a year', () => {
  const months = lastMonths(new Date('2026-03-31T23:00:00Z'));
  assert.deepEqual([months.length, months[0], months.at(-1)], [12, '2025-04', '2026-03']);
});

test('one state for each organization', () => {
  const plan = (status: Subscription['status'], endsAt: number | null) => ({ status, endsAt: endsAt === null ? null : new Date(endsAt) }) as Subscription;
  assert.deepEqual(
    [stateOf('active', null, 5), stateOf('active', plan('active', null), 5), stateOf('active', plan('trial', 9), 5), stateOf('active', plan('trial', 4), 5), stateOf('active', plan('pastDue', 9), 5), stateOf('active', plan('cancelled', 9), 5), stateOf('suspended', plan('trial', 9), 5)],
    ['open', 'open', 'trial', 'ended', 'pastDue', 'open', 'suspended'],
  );
});

test('growth: super-admins read it, and it counts each person once', async (t) => {
  const portal = await startPortal(t, 'growth', { PORTAL_ALLOWED_EMAILS: ROOT });
  if (!portal) return;
  const { call, db } = portal;
  const root = personOf(await call('POST', '/api/auth/signup', { body: { name: 'Root', email: ROOT, password: PASSWORD } }));
  const empty = (await call('GET', '/api/platform/growth', { as: root })).body;
  assert.deepEqual([empty.organizations, empty.people, empty.accounts, empty.countries, empty.largest], [0, 0, 1, [], []]);
  for (const slug of ['acme', 'oven', 'old']) await call('POST', '/api/platform/orgs', { as: root, body: { name: slug.toUpperCase(), slug } });
  const join = (org: string, email: string) => call('PUT', `/api/platform/orgs/${org}/members`, { as: root, body: { email, role: 'member', portals: ['crm'] } });
  for (const [org, email] of [['acme', 'a@x.com'], ['oven', 'a@x.com'], ['oven', 'b@x.com']] as const) assert.equal((await join(org, email)).status, 200);
  await db.collection('platformOrgs').updateOne({ _id: 'acme' as never }, { $set: { 'profile.country': 'IN' } });
  await db.collection('platformOrgs').updateOne({ _id: 'old' as never }, { $set: { status: 'suspended', createdAt: new Date(Date.now() - 800 * 86_400_000) } });

  const { status, body } = await call('GET', '/api/platform/growth', { as: root });
  assert.equal(status, 200);
  assert.deepEqual([body.organizations, body.fresh, body.people], [3, 2, 2]);
  assert.deepEqual(body.states, { open: 2, trial: 0, pastDue: 0, ended: 0, suspended: 1 });
  assert.deepEqual(body.countries, [{ country: '', count: 2 }, { country: 'IN', count: 1 }]);
  assert.deepEqual([body.months.length, body.months.at(-1).count, body.months.reduce((n: number, m: { count: number }) => n + m.count, 0)], [12, 2, 2]);
  assert.deepEqual(body.largest, [{ slug: 'oven', name: 'OVEN', people: 2 }, { slug: 'acme', name: 'ACME', people: 1 }]);

  const member = personOf(await call('POST', '/api/auth/signup', { body: { name: 'A', email: 'a@x.com', password: PASSWORD } }));
  assert.equal((await call('GET', '/api/platform/growth', { as: member })).status, 403);
});
