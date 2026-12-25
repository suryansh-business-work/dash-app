/** Continue with Google, over HTTP against the real server, with a Google of the test on this machine. */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import test, { type TestContext } from 'node:test';
import { personOf, startPortal, type Reply } from '../testing.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const CLIENT = 'client-1';
const SECRET = 'very secret';
type Claims = Record<string, unknown>;

/** Google's token address: it trades a code for the claims the test prepared, and checks the PKCE verifier like Google. */
async function startGoogle(t: TestContext) {
  const prepared = new Map<string, { claims: Claims; challenge: string }>();
  const asked: URLSearchParams[] = [];
  const server = createServer(async (req, res) => {
    let body = '';
    for await (const chunk of req) body += chunk;
    const form = new URLSearchParams(body);
    asked.push(form);
    const code = prepared.get(form.get('code') ?? '');
    prepared.delete(form.get('code') ?? '');
    const right = code && form.get('client_secret') === SECRET && createHash('sha256').update(form.get('code_verifier') ?? '').digest('base64url') === code.challenge;
    res.writeHead(right ? 200 : 400, { 'content-type': 'application/json' });
    const part = (value: unknown) => Buffer.from(JSON.stringify(value)).toString('base64url');
    res.end(JSON.stringify(right ? { id_token: `${part({ alg: 'RS256' })}.${part(code.claims)}.sig` } : { error: 'invalid_grant' }));
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => void server.close());
  return { url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/token`, prepared, asked };
}

const cookieOf = (reply: Reply): string => {
  const set = reply.headers.getSetCookie().filter((c) => c.startsWith('portal_google=')).at(-1) ?? '';
  return set.split(';')[0] ?? '';
};
const placeOf = (reply: Reply) => reply.headers.get('location') ?? '';

test('without a client id and secret there is no way to Google', async (t) => {
  const portal = await startPortal(t, 'googleoff', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_GOOGLE_CLIENT_ID: CLIENT, PORTAL_GOOGLE_CLIENT_SECRET: '' });
  if (!portal) return;
  assert.deepEqual((await portal.call('GET', '/api/auth/ways')).body, { google: false, company: false });
  assert.equal((await portal.call('GET', '/api/auth/google')).status, 404);
  assert.equal((await portal.call('GET', '/api/auth/google/callback?code=x&state=y')).status, 404);
  assert.equal((await portal.call('POST', '/api/auth/google/finish')).status, 400);
});

test('continue with Google', async (t) => {
  const google = await startGoogle(t);
  const portal = await startPortal(t, 'google', { PORTAL_ALLOWED_EMAILS: `${ROOT},asha@acme.com,zoe@outlook.example`, PORTAL_GOOGLE_CLIENT_ID: CLIENT, PORTAL_GOOGLE_CLIENT_SECRET: SECRET, PORTAL_GOOGLE_TOKEN_URL: google.url });
  if (!portal) return;
  const { call, db } = portal;
  let ips = 0;
  const ip = () => `198.51.100.${(ips += 1)}`;
  for (const [name, email] of [['Root', ROOT], ['Asha', 'asha@acme.com'], ['Zoe', 'zoe@outlook.example']] as const) personOf(await call('POST', '/api/auth/signup', { body: { name, email, password: PASSWORD }, ip: ip() }));

  const start = async (query = '') => {
    const reply = await call('GET', `/api/auth/google${query}`, { ip: ip() });
    assert.equal(reply.status, 302);
    const ask = new URL(placeOf(reply));
    return { cookie: cookieOf(reply), set: reply.headers.getSetCookie().join('\n'), ask, params: Object.fromEntries(ask.searchParams) as Record<string, string> };
  };
  type Start = Awaited<ReturnType<typeof start>>;
  /** Google sends them back with a code for these claims. */
  const back = (from: Start, more: Claims = {}, { state = from.params.state, cookie = from.cookie, code = `code-${ips}` } = {}) => {
    const claims = { iss: 'https://accounts.google.com', aud: CLIENT, exp: Date.now() / 1000 + 3600, nonce: from.params.nonce, email: 'Asha@acme.com', email_verified: true, hd: 'acme.com', ...more };
    google.prepared.set(code, { claims, challenge: from.params.code_challenge ?? '' });
    return call('GET', `/api/auth/google/callback?code=${code}&state=${state}`, { as: { cookie, setCookie: '' }, ip: ip() });
  };
  const finish = (cookie: string) => call('POST', '/api/auth/google/finish', { as: { cookie, setCookie: '' }, ip: ip() });
  const sessions = () => db.collection('sessions').countDocuments();

  await t.test('to Google with a state, a nonce and a PKCE challenge, which only this browser holds', async () => {
    assert.equal((await call('GET', '/api/auth/ways')).body.google, true);
    const [one, two] = [await start(), await start()];
    assert.equal(one.ask.origin + one.ask.pathname, 'https://accounts.google.com/o/oauth2/v2/auth');
    const { state, nonce, code_challenge: challenge, ...rest } = one.params;
    assert.deepEqual(rest, { client_id: CLIENT, redirect_uri: 'https://app.example.com/api/auth/google/callback', response_type: 'code', scope: 'openid email', prompt: 'select_account', code_challenge_method: 'S256' });
    for (const value of [state, nonce, challenge]) assert.match(value ?? '', /^[\w-]{43}$/);
    assert.notEqual(state, two.params.state);
    assert.match(one.set, /^portal_google=v1\..*; HttpOnly; SameSite=Lax; Path=\/api\/auth\/google; Max-Age=600; Secure$/);
    assert.ok(!one.set.includes(state ?? '-') && !one.ask.href.includes(SECRET));
  });

  await t.test('the account with that address is signed in to, once, and they go on to where they wanted', async () => {
    const reply = await back(await start('?next=%2Fprofile&page=acme-login'));
    assert.deepEqual([reply.status, placeOf(reply)], [302, '/login/acme-login?google=done&next=%2Fprofile']);
    assert.ok(!reply.headers.getSetCookie().some((c) => c.startsWith('portal_session=')), 'the callback signs nobody in by itself');
    assert.match(google.asked.at(-1)?.get('redirect_uri') ?? '', /^https:\/\/app\.example\.com/);
    const done = await finish(cookieOf(reply));
    assert.deepEqual([done.status, done.body.email], [200, 'asha@acme.com']);
    assert.match(personOf(done).setCookie, /portal_session=.*dashapp_sso=ey/s);
    assert.equal((await call('GET', '/api/auth/me', { as: personOf(done) })).body.user.email, 'asha@acme.com');
    assert.equal((await finish(cookieOf(reply))).status, 400, 'the same again');
  });

  await t.test('a wrong state, another browser, a used code, a wrong nonce and an answer for someone else sign nobody in', async () => {
    const before = await sessions();
    const [one, two] = [await start(), await start()];
    const replies = [
      await back(one, {}, { state: 'x'.repeat(43) }),
      await back(one, {}, { cookie: two.cookie }),
      await back(one, {}, { cookie: '' }),
      await back(one, { nonce: two.params.nonce }),
      await back(one, { aud: 'another-client' }),
      await back(one, { iss: 'https://evil.example' }),
      await back(one, { exp: Date.now() / 1000 - 1 }),
      await back(one, { email_verified: false }),
      await back({ ...one, params: { ...one.params, code_challenge: 'other' } }),
      await call('GET', `/api/auth/google/callback?state=${one.params.state}`, { as: { cookie: one.cookie, setCookie: '' }, ip: ip() }),
    ];
    for (const [i, reply] of replies.entries()) {
      assert.equal(placeOf(reply), '/signin?google=failed', `${i}`);
      assert.equal((await finish(cookieOf(reply))).status, 400);
    }
    const cancelled = await call('GET', `/api/auth/google/callback?error=access_denied&state=${one.params.state}`, { as: { cookie: one.cookie, setCookie: '' }, ip: ip() });
    assert.equal(placeOf(cancelled), '/signin?google=cancelled');
    assert.equal((await finish(one.cookie)).status, 400, 'the cookie of the start is no proof');
    assert.equal(await sessions(), before);
  });

  await t.test('nobody new is made, and an address Google cannot vouch for needs its password', async () => {
    const accounts = await db.collection('users').countDocuments();
    assert.equal(placeOf(await back(await start(), { email: 'new@gmail.com', hd: undefined })), '/signin?google=unknown');
    assert.equal(placeOf(await back(await start(), { email: 'zoe@outlook.example', hd: undefined })), '/signin?google=unproven');
    assert.equal(await db.collection('users').countDocuments(), accounts);
  });

  await t.test('a second step is still asked, and a new password in between ends it', async () => {
    const reply = await back(await start());
    const user = await db.collection('users').findOne({ email: 'asha@acme.com' });
    await db.collection('accountTwoFactor').insertOne({ _id: user!._id, app: { secret: 'v1.x.x.x', lastStep: 0 }, recovery: [] });
    const before = await sessions();
    const step = await finish(cookieOf(reply));
    assert.deepEqual([step.status, step.body.twoFactor.methods[0], step.headers.getSetCookie().some((c) => c.startsWith('portal_session='))], [200, 'app', false]);
    assert.equal(await sessions(), before);
    await db.collection('accountTwoFactor').deleteMany({});
    const late = await back(await start());
    await db.collection('users').updateOne({ email: 'asha@acme.com' }, { $set: { passwordHash: 'changed' } });
    assert.equal((await finish(cookieOf(late))).status, 400);
  });
});
