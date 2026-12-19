/**
 * A partner's account over HTTP, against the real server: what it opens is its profile and the way to the partner page.
 * Every other route is called, as a partner and as an account that is nowhere, and has to say the same to both.
 */
import assert from 'node:assert/strict';
import test from 'node:test';
import { routes } from '../routes.ts';
import { personOf, startMailServer, startPortal, type Person } from '../testing.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const PAGE = 'https://client.dashapp.cloud/partner';

/** What each part in brackets of a route can be, so its address can be made. */
const PARTS: Record<string, string> = {
  '([0-9a-f-]{36})': '0'.repeat(36), '([0-9a-f]{24})': '0'.repeat(24), '([a-z0-9][a-z0-9-]{0,38}[a-z0-9])': 'acme', '([a-z0-9-]{3,40})': 'acme-login',
  '([a-z0-9-]{1,40})': 'crm', '([^/]{3,254})': 'asha@acme.com', '([^/]{1,250})': 'acme-1', '(image|image-dark|logo)': 'logo', '(image|image-dark)': 'image',
  '(app|message)': 'app', '(claude|codex)': 'claude', '(staging|production|shared)': 'staging', '(staging|production)': 'staging', '([a-z][a-z0-9-]{1,30})': 'crm',
};
function addressOf(pattern: RegExp): string {
  let url = pattern.source.replace(/^\^|\$$/g, '').replaceAll('\\/', '/');
  for (const [part, value] of Object.entries(PARTS)) url = url.replaceAll(part, value);
  assert.match(url, pattern, `add a part of ${pattern.source} to PARTS`);
  return url;
}

/** All a partner may use: the own account. Whatever is added here opens for people from outside. */
const OWN = /^\/api\/(profile(\/|$)|auth\/signout$)/;
/** Answers about the person, which know that a partner is none of the organization's people. */
const ABOUT = ['/api/platform/me', '/api/login-pages/acme-login/access'];

test('partners: their own account, the way to the partner page, and nothing else', async (t) => {
  const portal = await startPortal(t, 'partner', { PORTAL_ALLOWED_EMAILS: ROOT });
  if (!portal) return;
  const { call, db } = portal;
  let ips = 0;
  const ip = () => `198.51.100.${(ips += 1)}`;
  const post = (url: string, body: unknown, as?: Person) => call('POST', url, { body, ...(as ? { as } : {}), ip: ip() });
  const signUp = (name: string, email: string, more: object = {}) => post('/api/auth/signup', { name, email, password: PASSWORD, ...more });
  const root = personOf(await signUp('Root', ROOT));
  for (const slug of ['acme', 'globex']) await call('POST', '/api/platform/orgs', { as: root, body: { name: slug === 'acme' ? 'Acme' : 'Globex', slug } });
  await call('PUT', '/api/platform/orgs/acme/logo', { as: root, body: { mime: 'image/png', data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==' } });
  const page = { enabled: true, slug: 'acme-login', heading: '', text: '', imageAlt: '', imageSide: 'left', panelTitle: '', panelText: '', brandColor: '#4a1fb8', support: '', showSignUp: true, version: 0 };
  assert.equal((await call('PUT', '/api/platform/orgs/acme/login-page', { as: root, body: page })).status, 200);
  for (const email of ['asha@acme.com', 'nobody@acme.com']) await call('PUT', '/api/platform/orgs/acme/members', { as: root, body: { email, role: 'member', portals: ['crm'] } });
  const partners = db.collection<{ _id: string; org: string; partner: string; emails: string[]; active: boolean; at: Date }>('platformPartners');
  // As partners.ts writes it (partners.test.ts).
  const approve = (org: string, partner: string, ...emails: string[]) => partners.insertOne({ _id: `${org}|${partner}`, org, partner, emails, active: true, at: new Date() });
  /** An account of a partner here, where no email can be sent to prove the address (signUp.test.ts): first a member, then no more. */
  const partnerAccount = async (name: string, email: string, partner: string, more: object = {}) => {
    await call('PUT', '/api/platform/orgs/acme/members', { as: root, body: { email, role: 'member', portals: ['crm'] } });
    personOf(await signUp(name, email, more));
    await call('DELETE', `/api/platform/orgs/acme/members/${email}`, { as: root });
    await approve('acme', partner, email);
    return personOf(await post('/api/auth/signin', { email, password: PASSWORD }));
  };

  const asha = personOf(await signUp('Asha', 'asha@acme.com'));
  // An account that is nowhere: its membership ended after it signed up.
  const nobody = personOf(await signUp('Nobody', 'nobody@acme.com'));
  await call('DELETE', '/api/platform/orgs/acme/members/nobody@acme.com', { as: root });
  let mira: Person;

  await t.test('signing in: the portals know a partner, and nobody learns more about an address than before', async () => {
    const stranger = await signUp('S', 'stranger@oven.com');
    assert.deepEqual([stranger.status, stranger.body], [403, { error: 'email: Sign-up on this portal is by invitation only' }]);
    mira = await partnerAccount('Mira', 'mira@oven.com', 'p1');
    assert.match(mira.setCookie, /dashapp_sso=ey/, 'the Client portal knows them by this');
    const me = (await call('GET', '/api/auth/me', { as: mira })).body;
    assert.deepEqual([me.user.email, me.admin, me.partner], ['mira@oven.com', false, true]);
    assert.deepEqual([(await call('GET', '/api/auth/me', { as: asha })).body.partner, (await call('GET', '/api/auth/me', { as: nobody })).body.partner], [false, false]);
    const wrong = await Promise.all(['mira@oven.com', 'stranger@oven.com'].map((email) => post('/api/auth/signin', { email, password: 'not the password' })));
    assert.deepEqual([wrong[0]?.status, wrong[0]?.body], [wrong[1]?.status, wrong[1]?.body]);
  });

  await t.test('the one way on is the partner page', async () => {
    assert.deepEqual((await call('GET', '/api/platform/me', { as: mira })).body, { admin: false, partnerUrl: PAGE, orgs: [] });
    assert.deepEqual((await call('GET', '/api/platform/me', { as: nobody })).body, { admin: false, partnerUrl: null, orgs: [] });
    assert.deepEqual((await call('GET', '/api/login-pages/acme-login/access', { as: mira })).body, { member: false, name: 'Acme', partner: true });
    assert.deepEqual((await call('GET', '/api/login-pages/acme-login/access', { as: nobody })).body, { member: false, name: 'Acme', partner: false });
    const sso = await call('GET', `/sso?return=${encodeURIComponent(PAGE)}`, { as: mira });
    assert.deepEqual([sso.status, sso.headers.get('location')], [302, PAGE]);
  });

  await t.test('their own profile works', async () => {
    assert.equal((await call('GET', '/api/profile', { as: mira })).body.user.email, 'mira@oven.com');
    assert.equal((await call('PUT', '/api/profile', { as: mira, body: { name: 'Mira O', dob: '' } })).body.name, 'Mira O');
    const data = await post('/api/profile/export', { currentPassword: PASSWORD }, mira);
    assert.deepEqual([data.body.organizations, data.body.partnerOf], [[], ['acme']]);
  });

  await t.test('every other route answers a partner as it answers an account that is nowhere', async () => {
    const opened: string[] = [];
    const closed = routes.filter((route) => !route.public).map((route) => ({ method: route.method, url: addressOf(route.pattern) })).filter(({ url }) => !OWN.test(url) && !ABOUT.includes(url));
    assert.ok(closed.length > 80, `${closed.length} routes`);
    for (const { method, url } of closed) {
      const body = method === 'GET' ? {} : { body: {} };
      const [partner, stranger, signedOut] = [await call(method, url, { as: mira, ...body }), await call(method, url, { as: nobody, ...body }), await call(method, url, body)];
      assert.deepEqual([partner.status, partner.body], [stranger.status, stranger.body], `${method} ${url}`);
      assert.equal(signedOut.status, 401, `${method} ${url}`);
      if (![403, 404].includes(partner.status)) opened.push(`${method} ${url}: ${partner.status}`);
    }
    assert.deepEqual(opened, []);
  });

  await t.test('members keep what they had: the apps and the logo of their organization only', async () => {
    assert.equal((await call('GET', '/api/platform/catalog', { as: asha })).status, 200);
    assert.equal((await call('GET', '/api/platform/orgs/acme/logo', { as: asha })).status, 200);
    assert.equal((await call('GET', '/api/platform/orgs/globex/logo', { as: asha })).status, 404);
    assert.equal((await call('GET', '/api/platform/orgs/acme/logo', { as: root })).status, 200);
  });

  await t.test('not a member: not listed, not counted, and nobody of the organization can change the account', async () => {
    const acme = (await call('GET', '/api/platform/orgs/acme', { as: root })).body;
    assert.deepEqual([acme.memberCount, acme.members.map((m: { email: string }) => m.email)], [1, ['asha@acme.com']]);
    const security = (await call('GET', '/api/platform/orgs/acme/security', { as: root })).body;
    assert.deepEqual(security.people.map((p: { email: string }) => p.email), ['asha@acme.com']);
    const reset = { email: 'mira@oven.com', reason: 'Lost the phone', currentPassword: PASSWORD };
    assert.equal((await post('/api/platform/orgs/acme/security/reset', reset, root)).status, 404);
    // A member whose account opens a partner page elsewhere: that takes a super-admin.
    await approve('globex', 'g1', 'asha@acme.com');
    await call('PUT', '/api/platform/orgs/acme/members', { as: root, body: { email: 'boss@acme.com', role: 'owner', portals: [] } });
    const boss = personOf(await signUp('Boss', 'boss@acme.com'));
    assert.match((await post('/api/platform/orgs/acme/security/reset', { ...reset, email: 'asha@acme.com' }, boss)).body.error, /Only a super-admin/);
  });

  await t.test('the address stays while an organization knows the partner by it, and nobody else can take it', async () => {
    const change = (as: Person, email: string) => call('PUT', '/api/profile/email', { as, body: { email, currentPassword: PASSWORD }, ip: ip() });
    const leave = await change(mira, 'new@oven.com');
    assert.equal(leave.status, 409);
    assert.match(leave.body.error, /^email: You are a partner of an organization with this address/);
    await approve('acme', 'p2', 'late@oven.com');
    assert.deepEqual((await change(nobody, 'late@oven.com')).body, { error: 'email: This address cannot be used. Choose another.' });
  });

  await t.test('the age an organization asks for, and its second step, hold for partners', async () => {
    const saved = await call('PUT', '/api/platform/orgs/acme/security', { as: root, body: { twoFactor: 'any', minAge: 18, version: 0 } });
    assert.equal(saved.status, 200, JSON.stringify(saved.body));
    assert.equal((await signUp('Late', 'late@oven.com')).body.error, 'dob: Enter your date of birth');
    assert.equal((await signUp('Late', 'late@oven.com', { dob: '2015-01-01' })).status, 403);
    const late = await partnerAccount('Late', 'late@oven.com', 'p2b', { dob: '1990-01-01' });
    assert.doesNotMatch(late.setCookie, /dashapp_sso=ey/, 'no portal before the second step is set up');
    assert.deepEqual((await call('GET', '/api/auth/me', { as: late })).body.setup, { rule: 'any', orgs: ['Acme'] });
    assert.equal((await call('GET', '/api/platform/me', { as: late })).status, 403);
    assert.equal((await call('GET', '/api/profile', { as: late })).status, 200);
    assert.equal((await signUp('S', 'stranger@oven.com')).body.error, 'email: Sign-up on this portal is by invitation only', 'a stranger is not asked for an age');
  });

  await t.test('a partner no more: no sign-up, and an account without a way on', async () => {
    await partners.updateMany({}, { $set: { active: false, emails: [] } });
    assert.deepEqual((await call('GET', '/api/platform/me', { as: mira })).body, { admin: false, partnerUrl: null, orgs: [] });
    assert.equal((await call('GET', '/api/auth/me', { as: mira })).body.partner, false);
    assert.equal((await signUp('Jo', 'jo@oven.com')).status, 403);
    const { body } = await call('PUT', '/api/profile/email', { as: mira, body: { email: 'new@oven.com', currentPassword: PASSWORD }, ip: ip() });
    assert.equal(body.email, 'new@oven.com', 'the address is free again');
  });
});

test('with codes by email, a partner is told before any code is sent', async (t) => {
  const mail = await startMailServer(t);
  const portal = await startPortal(t, 'partnermail', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_SMTP_URL: mail.url });
  if (!portal) return;
  const { call, db } = portal;
  const root = personOf(await call('POST', '/api/auth/signup', { body: { name: 'Root', email: ROOT, password: PASSWORD } }));
  await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Acme', slug: 'acme' } });
  await db.collection('platformPartners').insertOne({ org: 'acme', partner: 'p1', emails: ['mira@oven.com'], active: true, at: new Date() });
  const { challenge } = (await call('POST', '/api/auth/signup', { body: { name: 'Mira', email: 'mira@oven.com', password: PASSWORD } })).body.verify;
  const code = /\d{6}/.exec((await mail.next()).text)?.[0];
  const mira = personOf(await call('POST', '/api/auth/signup/confirm', { body: { challenge, code } }));
  const start = (as: Person, value: string) => call('POST', '/api/profile/contact/start', { as, body: { kind: 'email', value, currentPassword: PASSWORD } });
  assert.match((await start(mira, 'new@oven.com')).body.error, /^value: You are a partner/);
  assert.match((await start(root, 'new@oven.com')).body.error, /^value: This address is set in the server configuration/);
  assert.equal(mail.mails.length, 1, 'only the code of the sign-up');
});
