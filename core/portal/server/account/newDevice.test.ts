/** The email about a sign-in from a new device, over HTTP against the real server. */
import assert from 'node:assert/strict';
import test from 'node:test';
import type { ObjectId } from 'mongodb';
import { personOf, startMailServer, startPortal, type Person, type Reply } from '../testing.ts';
import { codeAt, stepAt } from './totp.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const SUBJECT = 'New sign-in to your DashApp account';
/** Only the cookie that names the browser, as after signing out. */
const browserOf = (reply: Reply): Person => {
  const cookie = /portal_device=[\w-]+/.exec(personOf(reply).setCookie)?.[0];
  assert.ok(cookie, 'the browser gets a cookie of its own');
  return { cookie, setCookie: '' };
};

test('a sign-in from a new device is told by email, a known one is not', async (t) => {
  const mail = await startMailServer(t);
  const portal = await startPortal(t, 'device', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_SMTP_URL: mail.url });
  if (!portal) return;
  const { call, db } = portal;
  const signIn = (ip: string, as?: Person) => call('POST', '/api/auth/signin', { body: { email: ROOT, password: PASSWORD }, ip, ...(as ? { as } : {}) });
  /** Every mail that came, after giving one that should not come the time to do so. */
  const mails = async (expected: number) => {
    for (let i = 0; i < 200 && mail.mails.length < expected; i++) await new Promise((resolve) => setTimeout(resolve, 50));
    await new Promise((resolve) => setTimeout(resolve, 400));
    assert.deepEqual(mail.mails.map((m) => m.subject), Array.from({ length: expected }, () => SUBJECT));
    return mail.mails.splice(0);
  };

  const signedUp = await call('POST', '/api/auth/signup', { body: { name: 'Root', email: ROOT, password: PASSWORD }, ip: '198.51.100.1' });
  const home = browserOf(signedUp);
  assert.match(personOf(signedUp).setCookie, /portal_device=[\w-]{43}; HttpOnly; SameSite=Strict; Path=\/api\/; Max-Age=34560000; Secure/);

  await t.test('nothing for the first device, the same browser elsewhere, or the same address without its cookie', async () => {
    assert.equal((await signIn('198.51.100.1')).status, 200);
    assert.equal((await signIn('198.51.100.9', home)).status, 200);
    await mails(0);
  });

  let away: Person;
  await t.test('a new browser at a new address: when, what, from where, and the way to secure the account', async () => {
    away = browserOf(await signIn('198.51.100.20'));
    const [letter] = await mails(1);
    assert.equal(letter?.to, ROOT);
    assert.match(letter?.text ?? '', /When: \d+ \w+ \d{4}, \d\d:\d\d UTC/);
    assert.match(letter?.text ?? '', /Device: Unknown browser\r?\nIP address: 198\.51\.100\.20/);
    assert.match(letter?.text ?? '', /Secure my account: https:\/\/app\.example\.com\/forgot-password/);
    await signIn('198.51.100.21', away);
    await mails(0);
    const stored = JSON.stringify(await db.collection('accountDevices').find().toArray());
    assert.ok(!stored.includes(away.cookie.split('=')[1] ?? '-'), 'only a hash of the cookie is kept');
  });

  await t.test('a wrong password tells nothing, and a cookie somebody made up is not a known device', async () => {
    assert.equal((await call('POST', '/api/auth/signin', { body: { email: ROOT, password: 'wrong' }, ip: '198.51.100.30' })).status, 401);
    await mails(0);
    await signIn('198.51.100.31', { cookie: 'portal_device=x', setCookie: '' });
    await mails(1);
  });

  await t.test('after a new password only the browser it was changed in is still known', async () => {
    const reply = await signIn('198.51.100.1', home);
    const me = { cookie: `${personOf(reply).cookie}; ${home.cookie}`, setCookie: '' };
    const next = 'another long password';
    assert.equal((await call('PUT', '/api/profile/password', { as: me, body: { currentPassword: PASSWORD, newPassword: next } })).status, 200);
    const again = (ip: string, as: Person) => call('POST', '/api/auth/signin', { body: { email: ROOT, password: next }, ip, as });
    await again('198.51.100.40', home);
    await mails(0);
    await again('198.51.100.41', away);
    await mails(1);
    await call('PUT', '/api/profile/password', { as: personOf(await again('198.51.100.1', home)), body: { currentPassword: next, newPassword: PASSWORD } });
    await mails(0);
  });

  await t.test('the app is known by its kind, and somebody who only just got an account is not warned about themselves', async () => {
    await db.collection('accountDevices').deleteMany({});
    const token = (email: string, ip: string) => call('POST', '/api/auth/token', { body: { email, password: PASSWORD }, ip });
    await token(ROOT, '198.51.100.50');
    assert.match((await mails(1))[0]?.text ?? '', /Device: Unknown browser \(the app\)/);
    await token(ROOT, '198.51.100.51');
    await mails(0);
    await db.collection('loginEvents').deleteMany({});
    await db.collection('accountDevices').deleteMany({});
    await signIn('198.51.100.52');
    await mails(0);
    // Long unused: the history is gone, but the account is not new.
    await db.collection('loginEvents').deleteMany({});
    await db.collection('accountDevices').deleteMany({});
    await db.collection('users').updateMany({}, { $set: { createdAt: new Date(Date.now() - 100 * 24 * 60 * 60_000) } });
    await signIn('198.51.100.53');
    await mails(1);
  });

  await t.test('with a second step the mail comes after the code, not after the password', async () => {
    const me = personOf(await signIn('198.51.100.53'));
    const { secret } = (await call('POST', '/api/profile/two-factor/app', { as: me, body: { currentPassword: PASSWORD } })).body as { secret: string };
    assert.equal((await call('POST', '/api/profile/two-factor/app/confirm', { as: me, body: { code: codeAt(secret, stepAt(Date.now())) } })).status, 200);
    for (let i = 0; i < 200 && mail.mails.length === 0; i++) await new Promise((resolve) => setTimeout(resolve, 50));
    mail.mails.splice(0);
    await db.collection<{ _id: ObjectId }>('accountTwoFactor').updateMany({}, { $set: { 'app.lastStep': 0 } });
    const { challenge } = (await signIn('198.51.100.60')).body.twoFactor;
    await mails(0);
    assert.equal((await call('POST', '/api/auth/two-factor', { body: { challenge, method: 'app', code: codeAt(secret, stepAt(Date.now())) }, ip: '198.51.100.60' })).status, 200);
    await mails(1);
  });
});
