/** How long a sign-in lasts, as the Tech portal sets it: what is taken from its event, and what the server does with it. */
import assert from 'node:assert/strict';
import test from 'node:test';
import type { ObjectId } from 'mongodb';
import { connectTestDb, personOf, startPortal, testDbUri, type Person } from '../testing.ts';

process.env.PORTAL_MONGODB_URI = testDbUri('sign-in-length');

const { receive } = await import('../platform/events.ts');
const { LENGTH_EVENT, parseLength, signInLength } = await import('./signInLength.ts');

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const told = (minutes: unknown, over = {}) => ({ id: 'e1', type: LENGTH_EVENT, source: 'tech', orgId: 'platform', occurredAt: '2026-12-24T10:00:00Z', actor: '', hops: 0, data: { minutes }, ...over });

test('a length is read from Tech only, and held between 15 minutes and 400 days', () => {
  const ms = (minutes: unknown) => parseLength(LENGTH_EVENT, told(minutes)).ms;
  assert.equal(ms(720), 12 * HOUR);
  assert.equal(ms(1), 15 * MINUTE);
  assert.equal(ms(null), 400 * 24 * HOUR, 'never');
  assert.equal(ms(1e12), 400 * 24 * HOUR);
  for (const bad of [undefined, 0, -5, '60', Number.NaN]) assert.throws(() => ms(bad), /invalid minutes/);
  assert.throws(() => parseLength(LENGTH_EVENT, told(60, { source: 'crm' })), /unexpected source/);
});

test('the newest length counts, and a usual one until there is any', async (t) => {
  if (!(await connectTestDb(t))) return;
  assert.deepEqual(await signInLength(), { longestMs: 30 * 24 * HOUR, idleMs: 24 * HOUR });
  await receive(LENGTH_EVENT, told(720))();
  assert.deepEqual(await signInLength(), { longestMs: 12 * HOUR, idleMs: 12 * HOUR });
  await receive(LENGTH_EVENT, told(60, { occurredAt: '2026-12-23T10:00:00Z' }))();
  assert.equal((await signInLength()).longestMs, 12 * HOUR, 'one that comes late changes nothing');
});

const claimsOf = (person: Person) => JSON.parse(Buffer.from(/dashapp_sso=[^.;]+\.([^.;]+)/.exec(person.setCookie)?.[1] ?? 'e30', 'base64url').toString());

test('a sign-in ends when its length is over, used or not', async (t) => {
  const portal = await startPortal(t, 'length', { PORTAL_ALLOWED_EMAILS: 'root@dashapp.cloud' });
  if (!portal) return;
  const { call, db } = portal;
  await db.collection<{ _id: string; ms: number; at: Date }>('accountSignInLength').insertOne({ _id: 'default', ms: 2 * HOUR, at: new Date() });
  const reply = await call('POST', '/api/auth/signup', { body: { name: 'Root', email: 'root@dashapp.cloud', password: 'correct horse battery' } });
  const root = personOf(reply);
  assert.match(root.setCookie, /portal_session=[^;]+;[^,]*Max-Age=7200/);
  const claims = claimsOf(root);
  assert.ok(claims.exp - claims.iat <= 7200 && claims.exp - claims.iat > 7100, 'the portals are not open longer than the sign-in');
  const signedIn = async () => (await call('GET', '/api/auth/me', { as: root })).body.user !== null;
  const sessions = db.collection<{ _id: ObjectId; createdAt: Date; lastSeenAt: Date }>('sessions');
  const age = (createdAt: number, lastSeenAt: number) => sessions.updateMany({}, { $set: { createdAt: new Date(Date.now() - createdAt), lastSeenAt: new Date(Date.now() - lastSeenAt) } });
  await age(1.9 * HOUR, 1.9 * HOUR);
  assert.equal(await signedIn(), true);
  await age(2.1 * HOUR, 0);
  assert.equal(await signedIn(), false, 'also one that was opened when it could last longer');
  assert.equal(await sessions.countDocuments(), 0);
});
