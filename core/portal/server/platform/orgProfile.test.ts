/** The details of an organization and its history, over HTTP against the real server. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { personOf, startPortal, type Person } from '../testing.ts';
import { EMPTY_PROFILE, isGstin, isTimeZone } from './orgProfileRules.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';

test('a GSTIN adds up, and a time zone is one', () => {
  for (const right of ['27AAPFU0939F1ZV', '29AAGCB7383J1Z4']) assert.equal(isGstin(right), true, right);
  for (const wrong of ['27AAPFU0939F1ZW', '27aapfu0939f1zv', '7AAPFU0939F1ZV', '']) assert.equal(isGstin(wrong), false, wrong);
  assert.deepEqual(['Asia/Kolkata', 'UTC', 'Nowhere/Land', '', 'a'.repeat(65)].map(isTimeZone), [true, true, false, false, false]);
});

test('the details of an organization: who may change them, what is told, and the history', async (t) => {
  const portal = await startPortal(t, 'profile', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_AMQP_URL: 'amqp://127.0.0.1:1' });
  if (!portal) return;
  const { call, db } = portal;
  const signUp = async (name: string, email: string) => personOf(await call('POST', '/api/auth/signup', { body: { name, email, password: PASSWORD } }));
  const root = await signUp('Root', ROOT);
  const org = (slug: string) => `/api/platform/orgs/${slug}`;
  for (const slug of ['acme', 'globex']) await call('POST', '/api/platform/orgs', { as: root, body: { name: slug, slug } });
  const invite = (slug: string, email: string, role: string) => call('PUT', `${org(slug)}/members`, { as: root, body: { email, role, portals: role === 'member' ? ['crm'] : [] } });
  await invite('acme', 'owner@acme.com', 'owner');
  await invite('acme', 'admin@acme.com', 'admin');
  await invite('acme', 'asha@acme.com', 'member');
  await invite('globex', 'boss@globex.com', 'owner');
  const [owner, admin, asha, boss] = [await signUp('Olive', 'owner@acme.com'), await signUp('Adam', 'admin@acme.com'), await signUp('Asha', 'asha@acme.com'), await signUp('Boris', 'boss@globex.com')];
  const save = (as: Person, body: object) => call('PUT', `${org('acme')}/profile`, { as, body: { ...EMPTY_PROFILE, ...body } });
  const outbox = db.collection<{ _id: string; routingKey: string; body: string }>('platformOutbox');
  const told = async () => {
    const [last] = await outbox.find({ routingKey: 'superadmin.org.upserted' }).sort({ createdAt: -1 }).limit(1).toArray();
    return JSON.parse(last?.body ?? '{}').data;
  };

  await t.test('empty at first; owners, admins and super-admins read it, members get 403 and others 404', async () => {
    assert.deepEqual((await call('GET', `${org('acme')}/profile`, { as: owner })).body, { org: { slug: 'acme', name: 'acme' }, profile: EMPTY_PROFILE, version: 1 });
    const statuses = await Promise.all([admin, root, asha, boss].map(async (as) => (await call('GET', `${org('acme')}/profile`, { as })).status));
    assert.deepEqual(statuses, [200, 200, 403, 404]);
    assert.deepEqual(await Promise.all([asha, boss].map(async (as) => (await save(as, { legalName: 'Mine', version: 1 })).status)), [403, 404]);
    assert.equal((await call('GET', `${org('acme')}/profile`)).status, 401);
  });

  await t.test('saving tells the portals, with everything they knew before unchanged', async () => {
    const reply = await save(admin, { legalName: ' Acme Pvt Ltd ', country: 'IN', currency: 'INR', taxSystem: 'gst', taxNumber: '27 aapfu0939f1zv', fiscalYearStart: 4, version: 1 });
    assert.equal(reply.status, 200, JSON.stringify(reply.body));
    assert.equal(reply.body.version, 2);
    assert.deepEqual([reply.body.profile.legalName, reply.body.profile.taxNumber], ['Acme Pvt Ltd', '27AAPFU0939F1ZV']);
    const { profile, ...before } = await told();
    assert.deepEqual(before, { slug: 'acme', name: 'acme', status: 'active', version: 2, logo: null, plan: null });
    assert.deepEqual(profile, reply.body.profile);
    assert.equal((await save(owner, { version: 1 })).status, 409, 'somebody else saved first');
    assert.match((await save(owner, { taxSystem: 'gst', taxNumber: 'x', version: 2 })).body.error, /^taxNumber: /);
    assert.match((await save(owner, { country: 'XX', version: 2 })).body.error, /^country: /);
    // Without a tax system there is no number, and a new name keeps the details.
    assert.equal((await save(owner, { legalName: 'Acme', taxNumber: 'left over', version: 2 })).body.profile.taxNumber, '');
    await call('PUT', org('acme'), { as: root, body: { name: 'Acme', status: 'active', version: 3 } });
    assert.equal((await told()).profile.legalName, 'Acme');
  });

  await t.test('an organization that is suspended is changed by super-admins only', async () => {
    await call('PUT', org('acme'), { as: root, body: { name: 'Acme', status: 'suspended', version: 4 } });
    assert.equal((await save(owner, { version: 5 })).status, 403);
    assert.equal((await save(root, { legalName: 'Acme', version: 5 })).status, 200);
  });

  await t.test('the history says who did what, without the numbers, to super-admins only', async () => {
    const lines = (await call('GET', `${org('acme')}/history`, { as: root })).body as Array<{ by: string; what: string }>;
    const text = lines.map((line) => `${line.by}: ${line.what}`);
    for (const expected of [
      `${ROOT}: Created acme`, `${ROOT}: Added asha@acme.com as member (crm)`, 'admin@acme.com: Changed the details: legal name, country, currency, start of the year, tax system, tax number',
      `${ROOT}: Renamed from acme to Acme`, `${ROOT}: Suspended`,
    ]) assert.ok(text.includes(expected), `${expected} in ${text.join('\n')}`);
    assert.ok(!text.join().includes('27AAPFU0939F1ZV'));
    assert.equal((await call('GET', `${org('acme')}/history`, { as: owner })).status, 403);
    await call('DELETE', `${org('acme')}/members/asha@acme.com`, { as: root });
    assert.equal((await call('GET', `${org('acme')}/history`, { as: root })).body[0].what, 'Removed asha@acme.com');
    await call('DELETE', org('acme'), { as: root, body: { confirmName: 'Acme' } });
    await call('POST', '/api/platform/orgs', { as: root, body: { name: 'New Acme', slug: 'acme' } });
    const fresh = (await call('GET', `${org('acme')}/history`, { as: root })).body as Array<{ what: string }>;
    assert.deepEqual(fresh.map((line) => line.what), ['Created New Acme']);
    assert.equal(await db.collection('platformOrgHistory').countDocuments({ org: 'acme', what: 'Deleted Acme' }), 1, 'the line of the deletion stays');
  });
});
