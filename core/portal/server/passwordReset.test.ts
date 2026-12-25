/** Forgot password, over HTTP against the real server with a mail server of its own. */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import test from 'node:test';
import { renderPasswordChangedEmail, renderResetEmail } from './platform/passwordEmails.ts';
import { personOf, startMailServer, startPortal } from './testing.ts';

const ROOT = 'root@dashapp.cloud';
const OLD = 'correct horse battery';
const NEW = 'a much better password';

test('the emails say what happened, with every value escaped', async () => {
  const url = 'https://app.example.com/reset-password#token=abc';
  const reset = await renderResetEmail({ name: 'Asha <b>', email: 'asha@acme.com', url, minutes: 30 });
  assert.ok(reset.html.includes(url));
  assert.ok(reset.html.includes('Asha &lt;b&gt;') && !reset.html.includes('Asha <b>'));
  assert.ok(reset.text.includes(`Choose a new password: ${url}`));
  assert.ok(reset.text.includes('once, for 30 minutes'));
  const changed = await renderPasswordChangedEmail({ name: 'Asha', email: 'asha@acme.com', url: 'https://app.example.com/forgot-password' });
  assert.equal(changed.subject, 'Your DashApp password was changed');
  assert.ok(changed.text.includes('signed out everywhere'));
});

test('a forgotten password is replaced through an emailed link that works once', async (t) => {
  const mail = await startMailServer(t, 'New sign-in to your DashApp account');
  const portal = await startPortal(t, 'reset', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_SMTP_URL: mail.url });
  if (!portal) return;
  const { call, db } = portal;
  const ask = (email: unknown, page?: string, ip = '203.0.113.2') => call('POST', '/api/auth/forgot', { body: { email, page }, ip });
  const reset = (token: string, password = NEW, ip = '203.0.113.3') => call('POST', '/api/auth/reset', { body: { token, password }, ip });
  const signIn = (email: string, password: string, ip = '203.0.113.4') => call('POST', '/api/auth/signin', { body: { email, password }, ip });
  const links = db.collection<{ _id: string; email: string; expiresAt: Date; createdAt: Date }>('passwordResets');
  const tokenIn = (text: string) => /#token=([\w-]+)/.exec(text)?.[1] ?? '';

  const root = personOf(await call('POST', '/api/auth/signup', { body: { name: 'Root', email: ROOT, password: OLD } }));
  await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Acme', slug: 'acme' } });

  let token = '';
  await t.test('the answer is the same for every address, and only the hash of the link is stored', async () => {
    const known = await ask(' Root@DashApp.cloud ');
    const unknown = await ask('nobody@example.com');
    assert.equal(known.status, 200);
    assert.deepEqual([known.status, known.body], [unknown.status, unknown.body]);
    assert.equal((await ask('not an address')).status, 400);
    const letter = await mail.next();
    assert.equal(letter.to, ROOT);
    assert.match(letter.text, /https:\/\/app\.example\.com\/reset-password#token=/);
    token = tokenIn(letter.text);
    assert.equal(token.length, 43);
    const [stored, ...others] = await links.find().toArray();
    assert.equal(others.length, 0);
    assert.equal(stored?._id, createHash('sha256').update(token).digest('hex'));
    assert.ok(!JSON.stringify(stored).includes(token));
    assert.equal((stored?.expiresAt.getTime() ?? 0) - (stored?.createdAt.getTime() ?? 0), 30 * 60_000);
    assert.equal((await signIn(ROOT, OLD)).status, 200, 'asking changes nothing');
  });

  await t.test('a bad password does not use the link up; a good one does, and ends every session', async () => {
    assert.equal((await reset(token, 'short')).status, 400);
    assert.equal((await reset('x'.repeat(43))).status, 400);
    const both = await Promise.all([reset(token), reset(token)]);
    assert.deepEqual(both.map((r) => r.status).sort(), [200, 400], 'two at once: one wins');
    assert.equal((await call('GET', '/api/auth/me', { as: root })).body.user, null);
    assert.equal(await db.collection('sessions').countDocuments(), 0);
    assert.equal((await signIn(ROOT, OLD)).status, 401);
    assert.equal((await signIn(ROOT, NEW)).status, 200);
    const again = await reset(token, 'yet another password');
    assert.equal(again.status, 400);
    assert.match(again.body.error, /expired or was already used/);
    assert.equal((await mail.next()).subject, 'Your DashApp password was changed');
  });

  await t.test('an old link, and one from before a password change, do not work', async () => {
    await ask(ROOT);
    const old = tokenIn((await mail.next()).text);
    await links.updateOne({}, { $set: { expiresAt: new Date(Date.now() - 1000) } });
    assert.equal((await reset(old)).status, 400);
    await links.deleteMany({});
    await ask(ROOT);
    const early = tokenIn((await mail.next()).text);
    await db.collection('users').updateOne({ email: ROOT }, { $set: { passwordHash: 'changed-in-the-meantime' } });
    assert.equal((await reset(early)).status, 400);
    await ask(ROOT);
    await new Promise((resolve) => setTimeout(resolve, 300));
    assert.equal(await links.countDocuments(), 0, 'the fourth email in an hour is not sent, and nobody is told');
  });

  await t.test("a temporary password works until it is replaced, also through the organization's own page", async () => {
    await db.collection('users').deleteMany({});
    const admin = personOf(await call('POST', '/api/auth/signup', { body: { name: 'Root', email: ROOT, password: OLD }, ip: '203.0.113.5' }));
    await call('POST', '/api/platform/orgs/acme/access', { as: admin, body: { name: 'Asha', email: 'asha@acme.com' } });
    const temporary = /Temporary password: (\S+)/.exec((await mail.next()).text)?.[1] ?? '';
    await ask('asha@acme.com', 'acme-team');
    const letter = await mail.next();
    assert.match(letter.text, /https:\/\/app\.example\.com\/login\/acme-team\/reset#token=/);
    assert.equal((await signIn('asha@acme.com', temporary)).status, 200);
    assert.equal((await reset(tokenIn(letter.text))).status, 200);
    assert.equal((await signIn('asha@acme.com', temporary)).status, 401);
    assert.equal((await signIn('asha@acme.com', NEW)).status, 200);
    assert.equal((await ask('asha@acme.com', '//evil.example')).status, 400, 'the page is a link of this app or nothing');
  });

  await t.test('asking and trying are rate limited per caller', async () => {
    const asked: number[] = [];
    for (let i = 0; i < 11; i++) asked.push((await ask(`someone${i}@example.com`, undefined, '203.0.113.20')).status);
    assert.deepEqual([asked.slice(0, 10).every((s) => s === 200), asked[10]], [true, 429]);
    const tried: number[] = [];
    for (let i = 0; i < 21; i++) tried.push((await reset('y'.repeat(43), NEW, '203.0.113.21')).status);
    assert.deepEqual([tried.slice(0, 20).every((s) => s === 400), tried[20]], [true, 429]);
  });
});

test('without a mail server the page says so instead of waiting for an email', async (t) => {
  const portal = await startPortal(t, 'nomail', { PORTAL_ALLOWED_EMAILS: ROOT });
  if (!portal) return;
  const reply = await portal.call('POST', '/api/auth/forgot', { body: { email: ROOT } });
  assert.equal(reply.status, 503);
  assert.match(reply.body.error, /cannot send email/);
});
