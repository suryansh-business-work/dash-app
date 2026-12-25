/** What someone sees who is only a partner of an organization: the way to the partner page and their own profile. */
import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';
import { openBrowser, type Browser, type Replies } from './testBrowser.ts';

let b: Browser;
before(async () => { b = await openBrowser(); });
after(() => b.close());

const PARTNER_URL = 'https://client.example.com/partner';
const USER = { email: 'gita@rao.test', name: 'Gita', dob: null, phone: null, createdAt: 1, hasAvatar: false, formats: { timeZone: '', dateFormat: '', timeFormat: '' } };
const ORG = { slug: 'acme', name: 'Acme', status: 'active', role: 'member', logoUrl: null, portals: [{ id: 'crm', name: 'CRM', url: 'https://crm.example.com' }] };

const open = (url: string, who: { partner?: boolean; admin?: boolean }, mine: object, more: Replies = {}) =>
  b.show('/src/App.tsx', 'App', {}, { url, answers: { 'GET /auth/me': { user: USER, db: null, ...who }, 'GET /platform/me': { admin: false, partnerUrl: null, orgs: [], ...mine }, ...more } });
const menu = async () => b.within(await b.page.findByRole('navigation', { name: 'Main navigation' })).getAllByRole('link').map((link) => link.textContent);

test('only a partner: one way on, and no list of portals', async () => {
  await open('/apps', { partner: true }, { partnerUrl: PARTNER_URL });
  const way = await b.page.findByRole('link', { name: 'Open my partner page' });
  assert.equal(way.getAttribute('href'), PARTNER_URL);
  assert.equal(b.address(), '/my-organizations', 'the apps are for members');
  assert.ok(b.page.getByRole('heading', { name: 'My partner page' }));
  assert.ok(!b.page.queryByText(/You have not been added to an organization/));
  assert.deepEqual(await menu(), ['My partner page', 'Profile']);
});

test('the name changes, the menu stays', async () => {
  await open('/profile', { partner: true }, { partnerUrl: PARTNER_URL }, { 'GET /profile': { user: USER, codesByEmail: false, activeSessions: 1, loginHistory: [] }, 'PUT /profile': { ...USER, name: 'Gita Rao' } });
  await b.page.findByLabelText('Full name');
  await b.type('Full name', 'Gita Rao');
  await b.press('Save details');
  await b.page.findByText('Your details were saved.');
  assert.deepEqual(await menu(), ['My partner page', 'Profile']);
});

test('members keep their organizations, also when they are a partner of another one', async () => {
  await open('/my-organizations', {}, { orgs: [ORG] });
  await b.page.findByRole('link', { name: 'CRM' });
  assert.deepEqual(await menu(), ['My organizations', 'Apps', 'Profile']);
  assert.ok(!b.page.queryByText('Open my partner page'));
  await open('/my-organizations', {}, { orgs: [ORG], partnerUrl: PARTNER_URL });
  await b.page.findByRole('link', { name: 'CRM' });
  assert.ok(b.page.getByRole('heading', { name: 'My organizations' }));
  assert.ok(b.page.getByRole('link', { name: 'Open my partner page' }));
  await open('/my-organizations/acme', {}, { orgs: [ORG], partnerUrl: PARTNER_URL });
  await b.page.findByRole('link', { name: 'CRM' });
  assert.ok(!b.page.queryByText('Open my partner page'), 'the page of one organization is about that one');
});

test('someone who is in nothing is told so', async () => {
  await open('/my-organizations', {}, {});
  await b.page.findByText('You have not been added to an organization yet. Ask your administrator.');
  assert.deepEqual(await menu(), ['My organizations', 'Apps', 'Profile']);
});

test("an organization's own login page sends its partners on, and strangers are still told", async () => {
  await open('/login/acme', { partner: true }, { partnerUrl: PARTNER_URL }, { 'GET /login-pages/acme/access': { member: false, name: 'Acme', partner: true } });
  await b.page.findByRole('link', { name: 'Open my partner page' });
  assert.equal(b.address(), '/my-organizations');
  await open('/login/acme', { partner: true }, { partnerUrl: PARTNER_URL }, { 'GET /login-pages/acme/access': { member: false, name: 'Acme', partner: false } });
  await b.page.findByText('You are not a member of Acme');
  await open('/login/acme', {}, { orgs: [ORG] }, { 'GET /login-pages/acme/access': { member: true, org: 'acme' } });
  await b.page.findByRole('link', { name: 'CRM' });
  assert.equal(b.address(), '/my-organizations/acme');
});
