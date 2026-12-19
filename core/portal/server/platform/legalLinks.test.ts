import assert from 'node:assert/strict';
import test from 'node:test';
import { CATALOG_FILE, connectTestDb, testDbUri } from '../testing.ts';

process.env.PORTAL_PUBLIC_ORIGIN = 'https://app.example.com';
process.env.PORTAL_ALLOWED_EMAILS = 'root@dashapp.cloud';
process.env.PORTAL_CATALOG_FILE = CATALOG_FILE;
process.env.PORTAL_MONGODB_URI = testDbUri('legal');

const { receive } = await import('./events.ts');
const { BRAND_EVENT, legalLinksOf, parseLegalLinks } = await import('./legalLinks.ts');
const { createOrg, orgs, setLogo } = await import('./tenants.ts');

type Values = Record<string, unknown>;
/** What the Admin portal tells when a brand was saved. */
const told = (org: string, at: string, values: Values, over: Values = {}) => ({
  id: 'brand-b1-1', type: BRAND_EVENT, source: 'admin', orgId: org, occurredAt: at, actor: '', hops: 0, data: { title: 'Brand', values }, ...over,
});
const DAY = '2026-12-19T10:00:00Z';

test('only web addresses of a genuine brand are read', () => {
  const read = (values: Values) => {
    const { termsUrl, privacyUrl } = parseLegalLinks(BRAND_EVENT, told('acme', DAY, values));
    return [termsUrl, privacyUrl];
  };
  assert.deepEqual(read({ termsUrl: ' https://acme.com/terms ', privacyUrl: 'http://acme.com/privacy' }), ['https://acme.com/terms', 'http://acme.com/privacy']);
  assert.deepEqual(read({ termsUrl: 'javascript:alert(1)', privacyUrl: 'https://user:pass@acme.com' }), ['', '']);
  assert.deepEqual(read({ termsUrl: 7, privacyUrl: `https://acme.com/${'x'.repeat(2000)}` }), ['', '']);
  assert.deepEqual(read({}), ['', '']);
  for (const [over, why] of [
    [{ source: 'crm' }, /unexpected source/], [{ type: 'admin.roles.created' }, /does not match/], [{ orgId: '../x' }, /invalid orgId/], [{ occurredAt: 'x' }, /invalid occurredAt/],
  ] as Array<[Values, RegExp]>) assert.throws(() => parseLegalLinks(BRAND_EVENT, told('acme', DAY, {}, over)), why);
});

test('the newest links of an organization are kept with it', async (t) => {
  if (!(await connectTestDb(t))) return;
  await createOrg({ name: 'Acme', slug: 'acme' }, 'root@dashapp.cloud');
  await createOrg({ name: 'Beta', slug: 'beta' }, 'root@dashapp.cloud');
  const hear = (org: string, at: string, values: Values) => receive(BRAND_EVENT, told(org, at, values))();
  const links = async (org: string) => {
    const doc = await orgs().findOne({ _id: org });
    return doc && legalLinksOf(doc);
  };
  assert.deepEqual(await links('acme'), { termsUrl: '', privacyUrl: '' });
  const now = { termsUrl: 'https://acme.com/terms', privacyUrl: 'https://acme.com/privacy' };
  await hear('acme', DAY, now);
  await hear('acme', DAY, now);
  await hear('acme', '2026-12-18T10:00:00Z', { termsUrl: 'https://acme.com/old' });
  assert.deepEqual(await links('acme'), now, 'one that comes late changes nothing');
  await setLogo('acme', { mime: 'image/jpeg', data: Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0, 16, 1, 2, 3]).toString('base64') }, 'root@dashapp.cloud');
  assert.deepEqual(await links('acme'), now, 'other changes keep them');
  await hear('nowhere', DAY, now);
  assert.deepEqual([await links('nowhere'), await links('beta')], [null, { termsUrl: '', privacyUrl: '' }]);
  await hear('acme', '2026-12-20T10:00:00Z', { termsUrl: '', privacyUrl: now.privacyUrl });
  assert.deepEqual(await links('acme'), { termsUrl: '', privacyUrl: now.privacyUrl }, 'and they can be taken away');
});
