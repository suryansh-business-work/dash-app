/** A company signs itself up, over HTTP against the real server with a mail server of the test. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { personOf, startMailServer, startPortal } from '../testing.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const PLAN = { name: 'Start', description: '', interval: 'month', prices: [{ currency: 'USD', amount: '49' }], trialDays: 14, seats: 2, portals: ['crm'], aiMonthlyUsd: null, offered: true, version: 0 };

test('a company signs itself up, only while a super-admin has that open', async (t) => {
  const mail = await startMailServer(t, 'New sign-in to your DashApp account');
  const portal = await startPortal(t, 'company', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_SMTP_URL: mail.url });
  if (!portal) return;
  const { call, db } = portal;
  let ips = 0;
  const post = (url: string, body: unknown, ip = `198.51.100.${(ips += 1)}`) => call('POST', url, { body, ip });
  const root = personOf(await post('/api/auth/signup', { name: 'Root', email: ROOT, password: PASSWORD }));
  const door = async (open: boolean) => {
    const { version } = (await call('GET', '/api/platform/company-sign-up', { as: root })).body;
    return call('PUT', '/api/platform/company-sign-up', { as: root, body: { open, version } });
  };
  const form = (more: object = {}, ip?: string) => post('/api/auth/company', { company: 'Oven & Co', name: 'Mira', email: 'mira@oven.com', password: PASSWORD, dob: '', plan, ...more }, ip);
  const confirm = (challenge: string, code: string, ip?: string) => post('/api/auth/company/confirm', { challenge, code }, ip);
  const codeIn = (text: string) => /: (\d{6})\b/.exec(text)?.[1] ?? assert.fail(text);
  const count = (name: string) => db.collection(name).countDocuments();
  let plan = 'a'.repeat(24);

  await t.test('closed: it says so, and nothing is made; it opens only with a plan to try', async () => {
    assert.deepEqual((await call('GET', '/api/auth/company')).body, { open: false, plans: [] });
    assert.equal((await form()).status, 403);
    assert.match((await door(true)).body.error, /^open: First offer a plan with trial days/);
    const hidden = (await call('POST', '/api/platform/plans', { as: root, body: { ...PLAN, name: 'Secret', offered: false } })).body.id;
    plan = (await call('POST', '/api/platform/plans', { as: root, body: PLAN })).body.id;
    assert.equal((await door(true)).status, 200);
    const rules = (await call('GET', '/api/auth/company')).body;
    assert.deepEqual([rules.open, rules.plans.map((p: { name: string }) => p.name)], [true, ['Start']]);
    assert.equal((await form({ plan: hidden })).status, 404, 'a plan that is not offered');
    assert.equal((await call('PUT', '/api/platform/company-sign-up', { body: { open: false, version: 1 } })).status, 401);
  });

  await t.test('the form makes nothing; the right code makes the account, its organization and the trial', async () => {
    const before = [await count('users'), await count('platformOrgs')];
    const { challenge, sentTo } = (await form()).body.verify;
    assert.equal(sentTo, 'm••••@oven.com');
    const code = codeIn((await mail.next()).text);
    assert.deepEqual([await count('users'), await count('platformOrgs')], before);
    const wrong = await confirm(challenge, code === '000000' ? '111111' : '000000');
    assert.deepEqual([wrong.status, wrong.body.error], [400, 'code: The code is not right, or it was already used']);
    const mira = personOf(await confirm(challenge, code));
    assert.match(mira.setCookie, /dashapp_sso=ey/);
    const { orgs } = (await call('GET', '/api/platform/me', { as: mira })).body;
    assert.deepEqual([orgs.length, orgs[0].slug, orgs[0].name, orgs[0].role, orgs[0].plan.status], [1, 'oven-co', 'Oven & Co', 'owner', 'trial']);
    assert.deepEqual(orgs[0].portals.map((p: { id: string }) => p.id).sort(), ['admin', 'crm']);
    assert.ok(Math.abs(orgs[0].plan.endsAt - Date.now() - 14 * 86_400_000) < 60_000);
    assert.equal((await confirm(challenge, code)).status, 400, 'the code works once');
    const lines = (await call('GET', '/api/platform/orgs/oven-co/history', { as: root })).body.map((line: { what: string }) => line.what);
    assert.ok(lines.includes('Signed up as Oven & Co, with a trial of the Start plan'), lines.join());
    assert.equal((await call('GET', '/api/platform/orgs', { as: mira })).status, 403, 'an owner of a company, no super-admin');
  });

  await t.test('an address with an account gets the same answer, and an email instead of a code', async () => {
    const reply = await form({ company: 'Other' });
    assert.deepEqual([reply.status, Object.keys(reply.body.verify)], [200, ['challenge', 'sentTo']]);
    const { subject, text } = await mail.next();
    assert.equal(subject, 'You already have a DashApp account');
    assert.doesNotMatch(text, /\d{6}/);
    for (let i = 0; i < 4; i++) assert.match((await confirm(reply.body.verify.challenge, '000000')).body.error, /^code: /);
    assert.equal((await confirm(reply.body.verify.challenge, '000000')).status, 400);
    assert.equal(await count('platformOrgs'), 1);
  });

  await t.test('a name that is taken, or is a portal, gets another address', async () => {
    for (const [company, email, slug] of [['Oven Co', 'jo@oven.com', 'oven-co-2'], ['CRM', 'kim@crm.com', /^crm-/]] as const) {
      const { challenge } = (await form({ company, email })).body.verify;
      const person = personOf(await confirm(challenge, codeIn((await mail.next()).text)));
      const got = (await call('GET', '/api/platform/me', { as: person })).body.orgs[0].slug as string;
      if (typeof slug === 'string') assert.equal(got, slug);
      else assert.match(got, slug);
    }
  });

  await t.test('closed again: a code that is on its way makes nothing, and one address cannot ask without end', async () => {
    const { challenge } = (await form({ email: 'late@oven.com' })).body.verify;
    const code = codeIn((await mail.next()).text);
    await door(false);
    assert.equal((await confirm(challenge, code)).status, 403);
    assert.equal(await db.collection('users').countDocuments({ email: 'late@oven.com' }), 0);
    await door(true);
    const statuses: number[] = [];
    for (let i = 0; i < 7; i++) statuses.push((await form({ email: `n${i}@oven.com` }, '203.0.113.77')).status);
    assert.deepEqual(statuses, [200, 200, 200, 200, 200, 200, 429]);
  });
});
