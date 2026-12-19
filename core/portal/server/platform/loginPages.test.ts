/** The organizations' own login pages, over HTTP against the real server (its own process, port, folder and database). */
import assert from 'node:assert/strict';
import test from 'node:test';
import { personOf, startPortal, type Person } from '../testing.ts';
import { DEFAULT_SETTINGS, DEFAULT_STANDARD, LOGIN_IMAGE_MAX_BYTES } from './loginPageSchemas.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
const JPEG = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0, 16, 1, 2, 3]);
const jpeg = { mime: 'image/jpeg', data: JPEG.toString('base64') };
const png = { mime: 'image/png', data: PNG.toString('base64') };

test('organizations set up their own login page, and people sign in through it', async (t) => {
  const portal = await startPortal(t, 'login', { PORTAL_ALLOWED_EMAILS: ROOT });
  if (!portal) return;
  const { call, db } = portal;

  const signUp = async (email: string) => personOf(await call('POST', '/api/auth/signup', { body: { name: email.split('@')[0], email, password: PASSWORD } }));
  const signIn = async (email: string) => personOf(await call('POST', '/api/auth/signin', { body: { email, password: PASSWORD } }));
  const page = (org: string) => `/api/platform/orgs/${org}/login-page`;

  const root = await signUp(ROOT);
  for (const [name, slug] of [['Acme & Sons', 'acme'], ['Beta', 'beta'], ['Acme & Sons', 'acme-2']]) {
    assert.equal((await call('POST', '/api/platform/orgs', { as: root, body: { name, slug } })).status, 200);
  }
  for (const [org, email, role] of [['acme', 'owner@acme.com', 'owner'], ['acme', 'admin@acme.com', 'admin'], ['acme', 'member@acme.com', 'member'], ['beta', 'owner@beta.com', 'owner']]) {
    assert.equal((await call('PUT', `/api/platform/orgs/${org}/members`, { as: root, body: { email, role, portals: role === 'member' ? ['crm'] : [] } })).status, 200);
  }
  const owner = await signUp('owner@acme.com');
  const admin = await signUp('admin@acme.com');
  const member = await signUp('member@acme.com');
  const outsider = await signUp('owner@beta.com');

  await t.test('only owners, admins and platform admins may read or change it', async () => {
    assert.equal((await call('GET', page('acme'))).status, 401);
    for (const as of [owner, admin, root]) {
      const { status, body } = await call('GET', page('acme'), { as });
      assert.equal(status, 200);
      assert.deepEqual(body.settings, DEFAULT_SETTINGS);
      assert.equal(body.version, 0);
      assert.equal(body.linkBase, 'https://app.example.com/login/');
    }
    const attempts: Array<[string, string, unknown?]> = [
      ['GET', page('acme')], ['PUT', page('acme'), { ...DEFAULT_SETTINGS, version: 0 }], ['DELETE', page('acme')],
      ['GET', `${page('acme')}/link`], ['GET', `${page('acme')}/image`], ['GET', `${page('acme')}/image-dark`], ['GET', `${page('acme')}/logo`],
    ];
    for (const [method, url, body] of attempts) {
      assert.equal((await call(method, url, { body })).status, 401, `${method} ${url} signed out`);
      assert.equal((await call(method, url, { as: member, body })).status, 403, `${method} ${url} as a member`);
      const other = await call(method, url, { as: outsider, body });
      assert.equal(other.status, 404, `${method} ${url} from another organization`);
      const missing = await call(method, url.replace('/acme/', '/nowhere/'), { as: outsider, body });
      assert.deepEqual(other.body, missing.body, 'another organization looks like one that does not exist');
    }
    assert.equal(await db.collection('platformLoginPages').countDocuments(), 0);
  });

  await t.test('a link is proposed and checked', async () => {
    const propose = async (as: Person, org: string) => (await call('GET', `${page(org)}/link`, { as })).body;
    assert.deepEqual(await propose(owner, 'acme'), { slug: 'acme-sons', available: true, message: null });
    const check = async (slug: string) => (await call('GET', `${page('acme')}/link?slug=${encodeURIComponent(slug)}`, { as: owner })).body;
    assert.equal((await check('acme')).available, true, 'its own address');
    assert.equal((await check('ACME-team')).slug, 'acme-team');
    for (const bad of ['beta', 'crm', 'signin', 'a', 'no spaces', 'dashapp-acme']) {
      const state = await check(bad);
      assert.equal(state.available, false, bad);
      assert.ok(state.message, bad);
    }
  });

  const settings = {
    ...DEFAULT_SETTINGS, enabled: true, slug: 'acme-team', heading: 'Welcome to Acme', text: 'Sign in with your work email.', imageAlt: 'Our workshop',
    imageSide: 'right', brandColor: '#FFD400', support: 'help@acme.com', panelTitle: 'Made by hand', panelText: 'In the same street since 1990.',
  };

  await t.test('bad settings are refused and nothing is saved', async () => {
    const save = (change: object) => call('PUT', page('acme'), { as: owner, body: { ...settings, version: 0, ...change } });
    for (const [change, message] of [
      [{ slug: '' }, /slug: Create the link/], [{ slug: 'no spaces' }, /slug:/], [{ slug: 'admin' }, /slug: This word is reserved/],
      [{ brandColor: 'red' }, /brandColor:/], [{ support: 'http://acme.com' }, /support:/], [{ support: 'javascript:alert(1)' }, /support:/],
      [{ image: { mime: 'image/svg+xml', data: png.data } }, /image/],
      [{ image: { mime: 'image/png', data: Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>').toString('base64') } }, /image: The file is not the image type/],
      [{ image: { mime: 'image/jpeg', data: png.data } }, /image: The file is not the image type/],
      [{ imageDark: { mime: 'image/png', data: JPEG.toString('base64') } }, /imageDark: The file is not the image type/],
      [{ panelTitle: 'x'.repeat(61) }, /panelTitle:/], [{ panelText: 'x'.repeat(141) }, /panelText:/],
      [{ logo: { mime: 'image/png', data: '' } }, /logo: Use a PNG/],
    ] as Array<[object, RegExp]>) {
      const reply = await save(change);
      assert.equal(reply.status, 400, JSON.stringify(change).slice(0, 80));
      assert.match(reply.body.error, message);
    }
    assert.equal((await save({ image: { mime: 'image/png', data: Buffer.concat([PNG, Buffer.alloc(LOGIN_IMAGE_MAX_BYTES)]).toString('base64') } })).status, 400, 'too large');
    for (const slug of ['beta', 'crm']) assert.equal((await save({ slug })).status, 409, slug);
    assert.equal(await db.collection('platformLoginPages').countDocuments(), 0);
  });

  await t.test('the page is saved with its image and shown to visitors, and tells nothing else', async () => {
    const saved = await call('PUT', page('acme'), { as: owner, body: { ...settings, version: 0, image: png } });
    assert.equal(saved.status, 200, JSON.stringify(saved.body));
    assert.equal(saved.body.version, 1);
    assert.equal(saved.body.updatedBy, 'owner@acme.com');
    assert.equal(saved.body.settings.support, 'mailto:help@acme.com');

    const shown = await call('GET', '/api/login-pages/acme-team');
    assert.equal(shown.status, 200);
    assert.equal(shown.headers.get('cache-control'), 'public, max-age=60');
    assert.equal(shown.headers.get('set-cookie'), null);
    // The whole answer: no people, no organization id, no settings the page does not show.
    assert.match(shown.body.imageUrl, /^\/api\/login-pages\/acme-team\/image\?v=\w+$/);
    assert.deepEqual(shown.body, {
      name: 'Acme & Sons', heading: 'Welcome to Acme', text: 'Sign in with your work email.', imageUrl: shown.body.imageUrl, imageDarkUrl: null, imageAlt: 'Our workshop',
      imageSide: 'right', panelTitle: 'Made by hand', panelText: 'In the same street since 1990.', brandColor: '#ffd400', logoUrl: null, support: 'mailto:help@acme.com', showSignUp: true,
      termsUrl: '', privacyUrl: '',
    });
    const legal = { termsUrl: 'https://acme.com/terms', privacyUrl: 'https://acme.com/privacy' };
    await db.collection<{ _id: string }>('platformOrgs').updateOne({ _id: 'acme' }, { $set: { legal: { ...legal, at: new Date() } } });
    const { body: linked } = await call('GET', '/api/login-pages/acme-team');
    assert.deepEqual([linked.termsUrl, linked.privacyUrl, linked.at], [legal.termsUrl, legal.privacyUrl, undefined]);
    assert.equal((await call('GET', page('acme'), { as: owner })).body.org.termsUrl, legal.termsUrl, 'the preview shows them too');

    const image = await call('GET', shown.body.imageUrl);
    assert.equal(image.status, 200);
    assert.ok(image.bytes.equals(PNG));
    assert.equal(image.headers.get('content-type'), 'image/png');
    assert.equal(image.headers.get('x-content-type-options'), 'nosniff');
    assert.match(image.headers.get('content-security-policy') ?? '', /default-src 'none'; sandbox/);
    assert.equal((await call('GET', '/api/login-pages/acme-team/logo')).status, 404);
    assert.equal((await call('GET', '/api/login-pages/acme-team/image-dark')).status, 404);
  });

  await t.test("the organization's logo is the default, and the page can have its own", async () => {
    await call('PUT', '/api/platform/orgs/acme/logo', { as: root, body: png });
    const withOrgLogo = (await call('GET', '/api/login-pages/acme-team')).body.logoUrl;
    assert.ok((await call('GET', withOrgLogo)).bytes.equals(PNG));
    const own = await call('PUT', page('acme'), { as: admin, body: { ...settings, version: 1, imageDark: jpeg, logo: jpeg } });
    assert.equal(own.body.version, 2);
    const dark = (await call('GET', '/api/login-pages/acme-team')).body.imageDarkUrl;
    assert.ok((await call('GET', dark)).bytes.equals(JPEG), 'dark mode has a picture of its own');
    assert.ok((await call('GET', own.body.imageDarkUrl, { as: owner })).bytes.equals(JPEG));
    assert.ok(own.body.imageUrl, 'an image left out of the save is kept');
    assert.ok((await call('GET', (await call('GET', '/api/login-pages/acme-team')).body.logoUrl)).bytes.equals(JPEG));
    const draft = await call('GET', own.body.logoUrl, { as: admin });
    assert.ok(draft.bytes.equals(JPEG));
    assert.match(draft.headers.get('cache-control') ?? '', /private/);
  });

  await t.test('two people editing at once do not overwrite each other', async () => {
    const reply = await call('PUT', page('acme'), { as: admin, body: { ...settings, version: 1 } });
    assert.equal(reply.status, 409);
    assert.match(reply.body.error, /Someone else changed/);
    assert.equal((await call('PUT', page('acme'), { as: admin, body: { ...settings, version: 0 } })).status, 409);
  });

  await t.test('a link belongs to one organization', async () => {
    const taken = await call('PUT', page('beta'), { as: outsider, body: { ...settings, version: 0 } });
    assert.equal(taken.status, 409);
    assert.match(taken.body.error, /^slug: This link is already used/);
    assert.equal((await call('GET', `${page('beta')}/link?slug=acme-team`, { as: outsider })).body.available, false);
    // Even when two saves race past the check, the database keeps one.
    const race = await Promise.all(['acme-2', 'beta'].map((org) => call('PUT', page(org), { as: root, body: { ...settings, slug: 'race-link', version: 0 } })));
    assert.deepEqual(race.map((r) => r.status).sort(), [200, 409]);
    // The plain proposal is free again for nobody: "acme-sons" goes to the first, the twin gets a number.
    await call('PUT', page('acme'), { as: owner, body: { ...settings, slug: 'acme-sons', version: 2 } });
    assert.equal((await call('GET', `${page('acme-2')}/link`, { as: root })).body.slug, 'acme-sons-2');
    assert.equal((await call('GET', `${page('acme')}/link`, { as: owner })).body.slug, 'acme-sons-2', 'a new link is never the current one');
  });

  await t.test('changing the link stops the old one', async () => {
    assert.equal((await call('GET', '/api/login-pages/acme-team')).status, 404);
    assert.equal((await call('GET', '/api/login-pages/acme-sons')).status, 200);
  });

  await t.test('a member lands in the organization; somebody else is told, and is not added', async () => {
    const viaLink = await signIn('member@acme.com');
    assert.match(viaLink.setCookie, /dashapp_sso=ey/, 'the portals accept the same sign-in');
    assert.deepEqual((await call('GET', '/api/login-pages/acme-sons/access', { as: viaLink })).body, { member: true, org: 'acme' });
    assert.deepEqual((await call('GET', '/api/login-pages/acme-sons/access', { as: root })).body, { member: true, org: 'acme' });

    const before = await db.collection('platformMembers').countDocuments();
    const stranger = await signIn('owner@beta.com');
    assert.deepEqual((await call('GET', '/api/login-pages/acme-sons/access', { as: stranger })).body, { member: false, name: 'Acme & Sons', partner: false });
    assert.equal(await db.collection('platformMembers').countDocuments(), before);
    const mine = (await call('GET', '/api/platform/me', { as: stranger })).body.orgs.map((o: { slug: string }) => o.slug);
    assert.deepEqual(mine, ['beta']);
    assert.equal((await call('GET', '/api/login-pages/acme-sons/access')).status, 401);
  });

  await t.test('an unknown, switched-off or suspended page gives the same answer', async () => {
    const unknown = await call('GET', '/api/login-pages/no-such-page');
    assert.equal(unknown.status, 404);
    const same = async (reason: string) => {
      for (const url of ['/api/login-pages/acme-sons', '/api/login-pages/acme-sons/image', '/api/login-pages/acme-sons/image-dark', '/api/login-pages/acme-sons/logo']) {
        const reply = await call('GET', url);
        assert.equal(reply.status, 404, `${reason} ${url}`);
        assert.deepEqual(reply.body, unknown.body, reason);
      }
      assert.equal((await call('GET', '/api/login-pages/acme-sons/access', { as: member })).status, 404, reason);
    };
    await call('PUT', page('acme'), { as: owner, body: { ...settings, slug: 'acme-sons', enabled: false, version: 3 } });
    await same('switched off');
    assert.equal((await call('GET', `${page('acme')}/image`, { as: owner })).status, 200, 'the setup still previews it');
    await call('PUT', page('acme'), { as: owner, body: { ...settings, slug: 'acme-sons', version: 4 } });
    const org = (await call('GET', '/api/platform/orgs/acme', { as: root })).body;
    await call('PUT', '/api/platform/orgs/acme', { as: root, body: { name: org.name, status: 'suspended', version: org.version } });
    await same('suspended');
    assert.equal((await call('GET', page('acme'), { as: owner })).status, 403);
    assert.equal((await call('GET', page('acme'), { as: root })).status, 200);
    await call('PUT', '/api/platform/orgs/acme', { as: root, body: { name: org.name, status: 'active', version: org.version + 1 } });
    // The address itself is always the app, which then shows the standard login page.
    const html = await Promise.all(['/login/acme-sons', '/login/no-such-page'].map((url) => call('GET', url)));
    assert.equal(html[0]?.status, html[1]?.status);
    assert.ok(html[0]?.bytes.equals(html[1]?.bytes ?? Buffer.alloc(0)));
  });

  await t.test('images can be removed, and a reset frees the link', async () => {
    const bare = await call('PUT', page('acme'), { as: owner, body: { ...settings, slug: 'acme-sons', version: 5, image: null, logo: null } });
    assert.equal(bare.body.imageUrl, null);
    assert.equal(bare.body.logoUrl, null);
    assert.equal((await call('GET', '/api/login-pages/acme-sons')).body.imageUrl, null);
    const reset = await call('DELETE', page('acme'), { as: owner });
    assert.deepEqual(reset.body.settings, DEFAULT_SETTINGS);
    assert.equal(reset.body.version, 0);
    assert.equal((await call('GET', '/api/login-pages/acme-sons')).status, 404);
    assert.equal((await call('GET', `${page('acme-2')}/link?slug=acme-sons`, { as: root })).body.available, true);
  });

  await t.test('deleting an organization deletes its login page', async () => {
    const pages = db.collection<{ _id: string }>('platformLoginPages');
    const left = (await pages.findOne({}))?._id ?? '';
    const org = (await call('GET', `/api/platform/orgs/${left}`, { as: root })).body;
    assert.equal((await call('DELETE', `/api/platform/orgs/${left}`, { as: root, body: { confirmName: org.name } })).status, 200);
    assert.equal(await pages.countDocuments({ _id: left }), 0);
  });

  await t.test('super-admins set the picture and the words of the standard page, and nobody else', async () => {
    const setup = '/api/platform/login-page';
    const body = { ...DEFAULT_STANDARD, panelTitle: 'Good morning', panelText: 'One sign-in for the whole group.', version: 0, image: png, imageDark: jpeg };
    const nothing = { imageUrl: null, imageDarkUrl: null, ...DEFAULT_STANDARD };
    assert.deepEqual((await call('GET', '/api/login-page')).body, nothing, 'the built-in look');
    for (const [method, url] of [['GET', setup], ['PUT', setup], ['DELETE', setup], ['GET', `${setup}/image`]] as const) {
      assert.equal((await call(method, url, { body: method === 'PUT' ? body : undefined })).status, 401, `${method} ${url} signed out`);
      assert.equal((await call(method, url, { as: owner, body: method === 'PUT' ? body : undefined })).status, 403, `${method} ${url} as an owner of an organization`);
    }
    assert.equal((await call('PUT', setup, { as: root, body: { ...body, panelTitle: 'x'.repeat(61) } })).status, 400);
    const saved = await call('PUT', setup, { as: root, body });
    assert.equal(saved.status, 200, JSON.stringify(saved.body));
    assert.equal(saved.body.version, 1);
    assert.equal((await call('PUT', setup, { as: root, body })).status, 409, 'an old version');
    const shown = (await call('GET', '/api/login-page')).body;
    assert.deepEqual(shown, { ...nothing, panelTitle: 'Good morning', panelText: 'One sign-in for the whole group.', imageUrl: shown.imageUrl, imageDarkUrl: shown.imageDarkUrl });
    assert.ok((await call('GET', shown.imageUrl)).bytes.equals(PNG));
    assert.ok((await call('GET', shown.imageDarkUrl)).bytes.equals(JPEG));
    // It is no organization's page: no link leads to it.
    assert.equal((await call('GET', '/api/login-pages/@standard')).status, 404);
    assert.deepEqual((await call('DELETE', setup, { as: root })).body.settings, DEFAULT_STANDARD);
    assert.deepEqual((await call('GET', '/api/login-page')).body, nothing);
  });

  await t.test('the public address is rate limited per caller, and so is sign-in', async () => {
    const codes = new Set<number>();
    for (let i = 0; i < 31; i++) for (const r of await Promise.all(Array.from({ length: 10 }, () => call('GET', '/api/login-pages/no-such-page', { ip: '203.0.113.9' })))) codes.add(r.status);
    assert.deepEqual([...codes].sort(), [404, 429]);
    assert.equal((await call('GET', '/api/login-pages/no-such-page', { ip: '203.0.113.10' })).status, 404);
    const tries: number[] = [];
    for (let i = 0; i < 6; i++) tries.push((await call('POST', '/api/auth/signin', { ip: '203.0.113.11', body: { email: 'member@acme.com', password: 'wrong-password' } })).status);
    assert.deepEqual(tries, [401, 401, 401, 401, 401, 429]);
  });
});
