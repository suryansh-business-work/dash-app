/** Who may sign up as a partner: what the Admin portal tells, in whatever order it arrives. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { CATALOG_FILE, connectTestDb, testDbUri } from '../testing.ts';

process.env.PORTAL_PUBLIC_ORIGIN = 'https://app.example.com';
process.env.PORTAL_ALLOWED_EMAILS = 'root@dashapp.cloud';
process.env.PORTAL_CATALOG_FILE = CATALOG_FILE;
process.env.PORTAL_MONGODB_URI = testDbUri('partners');

const { getDb } = await import('../db.ts');
const { askForPartners, parseEnvelope, receive } = await import('./events.ts');
const { parsePartner, partnerOrgs, partnerPage, PARTNER_EVENT } = await import('./partners.ts');
const { createOrg, deleteOrg, getOrg, invited, isOnlyPartner, listOrgs, myOrgs, updateOrg, upsertMember } = await import('./tenants.ts');
const { orgSecurity, rulesFor, minAgeFor } = await import('../account/orgSecurity.ts');

type Values = Record<string, unknown>;
const ROOT = 'root@dashapp.cloud';
const NOON = '2026-12-19T12:00:00.000Z';
/** What the Admin portal's `tell_account` publishes (core/platform/portals/admin/server/src/onboarding/settings.rs). */
const told = (values: Values, over: Values = {}, org: unknown = 'acme') => ({
  id: 'e1', type: PARTNER_EVENT, source: 'admin', orgId: '', occurredAt: NOON, actor: '', hops: 0,
  data: { org, values: { partner: 'p1', name: 'Blue Oven', kinds: ['supplier'], active: true, emails: ['mira@oven.com'], ...values } }, ...over,
});

test('only genuine words of the Admin portal are read, and only what is needed', () => {
  const read = parsePartner(PARTNER_EVENT, told({ emails: [' Mira@Oven.com ', 'mira@oven.com', 'not an address', 7, 'jo@oven.com'] }));
  assert.deepEqual(read, { _id: 'acme|p1', org: 'acme', partner: 'p1', emails: ['mira@oven.com', 'jo@oven.com'], active: true, at: new Date(NOON) });
  assert.deepEqual(parsePartner(PARTNER_EVENT, told({}, { orgId: 'acme' })).org, 'acme');
  for (const values of [{ active: false }, { active: 'yes' }, { active: true, emails: 'mira@oven.com' }]) {
    assert.deepEqual(parsePartner(PARTNER_EVENT, told(values)).emails, [], 'anything unclear opens nothing');
  }
  for (const [body, why] of [
    [told({}, { source: 'crm' }), /unexpected source/], [told({}, { source: 'client' }), /unexpected source/], [told({}, { type: 'admin.partner-forms.snapshot' }), /does not match/],
    [told({}, {}, '../x'), /invalid data.org/], [told({}, {}, null), /invalid data.org/], [told({}, { orgId: 'beta' }), /invalid data.org/], [told({}, { data: { org: 'acme' } }), /missing data.values.partner/],
    [told({ partner: '' }), /missing data.values.partner/], [told({ partner: 'x'.repeat(201) }), /missing data.values.partner/], [told({}, { occurredAt: 'x' }), /invalid occurredAt/], [null, /not a JSON object/],
  ] as Array<[unknown, RegExp]>) assert.throws(() => receive(PARTNER_EVENT, body), why);
  assert.equal(parseEnvelope(PARTNER_EVENT, told({}), 'admin').orgId, '');
  assert.equal(partnerPage(), 'https://client.dashapp.cloud/partner');
});

test('who is a partner now decides: the newest word wins, and nothing else of the organization opens', async (t) => {
  if (!(await connectTestDb(t))) return;
  const hear = (values: Values, at = NOON, org = 'acme') => receive(PARTNER_EVENT, JSON.parse(JSON.stringify(told(values, { occurredAt: at }, org))))();
  const orgsOf = async (email: string) => (await partnerOrgs(email)).map((p) => p.org);
  for (const [slug, name] of [['acme', 'Acme'], ['beta', 'Beta']] as const) await createOrg({ name, slug }, ROOT);
  await upsertMember('acme', { email: 'asha@acme.com', role: 'member', portals: ['crm'] }, ROOT);

  await t.test('an approved partner may sign up, and is no member', async () => {
    assert.equal(await invited('mira@oven.com'), false);
    await hear({ emails: ['mira@oven.com', 'jo@oven.com'] });
    assert.deepEqual([await invited(' Mira@Oven.com '), await invited('jo@oven.com'), await invited('stranger@oven.com')], [true, true, false]);
    assert.deepEqual([await isOnlyPartner('mira@oven.com'), await isOnlyPartner('asha@acme.com'), await isOnlyPartner('stranger@oven.com'), await isOnlyPartner(ROOT)], [true, false, false, false]);
    assert.deepEqual(await myOrgs('mira@oven.com'), { admin: false, partnerUrl: 'https://client.dashapp.cloud/partner', orgs: [] });
    assert.equal((await myOrgs('asha@acme.com')).partnerUrl, null);
    const acme = await getOrg('acme');
    assert.deepEqual([acme.memberCount, acme.members.map((m) => m.email)], [1, ['asha@acme.com']]);
    assert.equal((await listOrgs()).find((o) => o.slug === 'acme')?.memberCount, 1);
  });

  await t.test('a member can be a partner of another organization as well', async () => {
    await hear({ partner: 'p9', emails: ['asha@acme.com'] }, NOON, 'beta');
    assert.equal(await isOnlyPartner('asha@acme.com'), false);
    const mine = await myOrgs('asha@acme.com');
    assert.deepEqual([mine.orgs.map((o) => o.slug), mine.partnerUrl], [['acme'], 'https://client.dashapp.cloud/partner']);
  });

  await t.test('an older event changes nothing, a newer one takes an email or the partner away', async () => {
    await hear({ emails: ['mira@oven.com'] }, '2026-12-19T12:00:05.000Z');
    assert.equal(await invited('jo@oven.com'), false, 'this email is gone');
    await hear({ emails: ['mira@oven.com', 'jo@oven.com'] }, '2026-12-19T12:00:04.000Z');
    assert.equal(await invited('jo@oven.com'), false, 'and an event that was late does not bring it back');
    await hear({ active: false, emails: [] }, '2026-12-19T12:00:10.000Z');
    assert.equal(await invited('mira@oven.com'), false);
    await hear({}, '2026-12-19T12:00:09.000Z');
    assert.equal(await invited('mira@oven.com'), false);
    await hear({}, '2026-12-19T12:00:11.000Z');
    await hear({}, '2026-12-19T12:00:11.000Z');
    assert.equal(await invited('mira@oven.com'), true, 'approved again, told twice');
    // The end of a partner nobody heard of before counts too.
    await hear({ partner: 'p2', active: false, emails: [] }, '2026-12-19T13:00:00.000Z');
    await hear({ partner: 'p2', emails: ['late@oven.com'] }, '2026-12-19T12:59:00.000Z');
    assert.equal(await invited('late@oven.com'), false);
  });

  await t.test('what is written down about a partner has no name or kind', async () => {
    const doc = await getDb().collection<{ _id: string }>('platformPartners').findOne({ _id: 'acme|p1' });
    assert.deepEqual(Object.keys(doc ?? {}).sort(), ['_id', 'active', 'at', 'emails', 'org', 'partner']);
  });

  await t.test('the age and the second step an organization asks for hold for its partners, not for strangers', async () => {
    await orgSecurity().insertOne({ _id: 'acme', twoFactor: 'app', minAge: 18, version: 1, updatedAt: new Date(), updatedBy: ROOT });
    await orgSecurity().insertOne({ _id: 'beta', twoFactor: 'any', minAge: 21, version: 1, updatedAt: new Date(), updatedBy: ROOT });
    assert.deepEqual(await rulesFor('mira@oven.com'), { rule: 'app', orgs: ['Acme'] });
    assert.equal(await minAgeFor('mira@oven.com'), 18);
    assert.deepEqual(await rulesFor('asha@acme.com'), { rule: 'app', orgs: ['Acme'] }, 'member of one, partner of the other: the strictest');
    assert.equal(await minAgeFor('asha@acme.com'), 21);
    assert.deepEqual([await rulesFor('stranger@oven.com'), await minAgeFor('stranger@oven.com')], [{ rule: 'off', orgs: [] }, 0]);
  });

  await t.test('a suspended, deleted or unknown organization has no partners', async () => {
    await hear({}, NOON, 'nowhere');
    assert.deepEqual(await orgsOf('mira@oven.com'), ['acme']);
    await updateOrg('acme', { name: 'Acme', status: 'suspended', version: 1 }, ROOT);
    assert.equal(await invited('mira@oven.com'), false);
    await updateOrg('acme', { name: 'Acme', status: 'active', version: 2 }, ROOT);
    assert.equal(await invited('mira@oven.com'), true);
    await deleteOrg('acme', { confirmName: 'Acme' }, ROOT);
    await createOrg({ name: 'Acme', slug: 'acme' }, ROOT);
    assert.equal(await invited('mira@oven.com'), false, 'a new organization with the old address starts empty');
  });

  await t.test('at every connection the super-admin asks the Admin portals for their partners, with a key it may publish', async () => {
    process.env.PORTAL_AMQP_URL = 'amqp://rabbitmq.invalid';
    await askForPartners();
    delete process.env.PORTAL_AMQP_URL;
    const [asked] = await getDb().collection<{ _id: string; routingKey: string; body: string }>('platformOutbox').find({ routingKey: /partners/ }).toArray();
    const { id, occurredAt, ...event } = JSON.parse(asked?.body ?? '{}') as Values;
    assert.equal(asked?.routingKey, 'superadmin.partners.requested');
    assert.equal(id, asked?._id);
    assert.ok(Date.parse(String(occurredAt)));
    assert.deepEqual(event, { type: 'superadmin.partners.requested', source: 'superadmin', orgId: '', actor: '', hops: 0, data: {} });
  });
});
