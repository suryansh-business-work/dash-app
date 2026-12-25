/** Signing up over HTTP, against the real server: partners prove their address with a code, everybody else signs up as before. */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import test from 'node:test';
import { personOf, startMailServer, startPortal, type Person, type Reply } from '../testing.ts';

const ROOT = 'root@dashapp.cloud';
const PASSWORD = 'correct horse battery';
const STRANGER = { error: 'email: Sign-up on this portal is by invitation only' };
const OVER = { error: 'This took too long or was already finished. Start again.' };
const WRONG = { error: 'code: The code is not right, or it was already used' };
const TERMS = { minAge: 0, termsUrl: 'https://example.com/terms', privacyUrl: '', termsVersion: '1', deletionOn: false, deletionDays: 30 };

test('a partner proves the address with a code before there is an account', async (t) => {
  const mail = await startMailServer(t, 'New sign-in to your DashApp account');
  const portal = await startPortal(t, 'signup', { PORTAL_ALLOWED_EMAILS: ROOT, PORTAL_SMTP_URL: mail.url });
  if (!portal) return;
  const { call, db } = portal;
  let ips = 0;
  const post = (url: string, body: unknown, ip = `198.51.100.${(ips += 1)}`) => call('POST', url, { body, ip });
  const signUp = (email: string, more: object = {}, ip?: string) => post('/api/auth/signup', { name: 'Mira', email, password: PASSWORD, ...more }, ip);
  const confirm = (challenge: string, code: string) => post('/api/auth/signup/confirm', { challenge, code });
  const resend = (challenge: string) => post('/api/auth/signup/send', { challenge });
  const codeOf = async (to: string): Promise<string> => {
    const { to: got, subject, text } = await mail.next();
    assert.deepEqual([got, subject], [to, 'Your DashApp code']);
    return /: (\d{6})\b/.exec(text)?.[1] ?? assert.fail(text);
  };
  /** The form filled in, and the code that came. */
  const asked = async (email: string, more: object = {}): Promise<{ challenge: string; code: string }> => {
    const reply = await signUp(email, more);
    assert.equal(reply.status, 200, JSON.stringify(reply.body));
    return { challenge: reply.body.verify.challenge, code: await codeOf(email) };
  };
  const other = (code: string) => (code === '000000' ? '111111' : '000000');
  const accounts = (email: string) => db.collection('users').countDocuments({ email });
  const answer = ({ status, body }: Reply) => [status, body];

  const root: Person = personOf(await signUp(ROOT));
  await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Acme', slug: 'acme' } });
  assert.equal((await call('PUT', '/api/platform/accounts/policy', { as: root, body: { ...TERMS, version: 0 } })).status, 200);
  const partners = db.collection<{ _id: string; org: string; partner: string; emails: string[]; active: boolean; at: Date }>('platformPartners');
  // As partners.ts writes it (partners.test.ts).
  const approve = (name: string) => partners.insertOne({ _id: `acme|${name}`, org: 'acme', partner: name, emails: [`${name}@oven.com`], active: true, at: new Date() });
  for (const name of ['mira', 'jo', 'slow', 'guess', 'gone', 'many', 'twice', 'young', 'both']) await approve(name);

  await t.test('the form alone makes nothing; the right code makes the account, the consent and the session', async () => {
    const before = { sessions: await db.collection('sessions').countDocuments(), consents: await db.collection('accountConsents').countDocuments() };
    const reply = await signUp(' Mira@Oven.com ', { name: 'Click example.com' });
    assert.deepEqual([reply.status, Object.keys(reply.body), reply.body.verify.sentTo, reply.headers.getSetCookie()], [200, ['verify'], 'm••••@oven.com', []]);
    const text = (await mail.next()).text;
    assert.match(text, /^Hi there,/, 'the name somebody typed does not go to a mailbox that may not be theirs');
    assert.doesNotMatch(text, /Click|Change it under Profile/);
    const code = /: (\d{6})\b/.exec(text)?.[1] ?? '';
    const { challenge } = reply.body.verify;
    assert.equal(await accounts('mira@oven.com'), 0);
    assert.deepEqual({ sessions: await db.collection('sessions').countDocuments(), consents: await db.collection('accountConsents').countDocuments() }, before);
    assert.equal((await post('/api/auth/signin', { email: 'mira@oven.com', password: PASSWORD })).status, 401);
    const kept = JSON.stringify(await db.collection('accountChallenges').findOne({ purpose: 'sign-up' }));
    for (const secret of [PASSWORD, challenge, `"${code}"`]) assert.ok(!kept.includes(secret), 'only hashes are kept');

    const done = await confirm(challenge, ` ${code.slice(0, 3)} ${code.slice(3)} `);
    assert.deepEqual([done.status, done.body.email, done.body.name], [200, 'mira@oven.com', 'Click example.com']);
    const mira = personOf(done);
    assert.equal((await call('GET', '/api/auth/me', { as: mira })).body.partner, true);
    assert.equal((await call('GET', '/api/profile/privacy', { as: mira })).body.consents[0].how, 'sign-up');
    assert.equal((await post('/api/auth/signin', { email: 'mira@oven.com', password: PASSWORD })).status, 200);

    const again = await confirm(challenge, code);
    assert.deepEqual([...answer(again), again.headers.getSetCookie()], [400, OVER, []], 'the same code again');
  });

  await t.test('an account that is there already: the answer it always was, and no mail', async () => {
    assert.deepEqual(answer(await signUp('mira@oven.com')), [409, { error: 'email: An account with this email already exists' }]);
    assert.equal(await db.collection('accountChallenges').countDocuments({ purpose: 'sign-up' }), 0);
  });

  await t.test('a wrong code, one that is not six digits, and the code of another address', async () => {
    const [jo, slow] = [await asked('jo@oven.com'), await asked('slow@oven.com')];
    assert.deepEqual(answer(await confirm(jo.challenge, other(jo.code))), [400, WRONG]);
    assert.deepEqual(answer(await confirm(jo.challenge, '12ab')), [400, { error: 'code: Enter the 6 digits' }]);
    if (slow.code !== jo.code) assert.deepEqual(answer(await confirm(jo.challenge, slow.code)), [400, WRONG]);
    assert.deepEqual(answer(await confirm('x'.repeat(43), jo.code)), [400, OVER]);
    assert.equal(await accounts('jo@oven.com'), 0);
    personOf(await confirm(jo.challenge, jo.code));
  });

  await t.test('a challenge for something else does not make an account', async () => {
    const challenges = db.collection<{ _id: string; purpose: string }>('accountChallenges');
    const waiting = (await challenges.findOne({ purpose: 'sign-up' })) ?? assert.fail('slow@oven.com still waits');
    await challenges.insertOne({ ...waiting, _id: createHash('sha256').update('hand').digest('hex'), purpose: 'email' });
    assert.deepEqual(answer(await confirm('hand', '123456')), [400, OVER]);
    assert.deepEqual(answer(await resend('hand')), [400, OVER]);
  });

  await t.test('too late', async () => {
    const { challenge, code } = await asked('slow@oven.com');
    await db.collection('accountChallenges').updateMany({ purpose: 'sign-up' }, { $set: { expiresAt: new Date(Date.now() - 1000) } });
    assert.deepEqual(answer(await confirm(challenge, code)), [400, OVER]);
    assert.deepEqual(answer(await resend(challenge)), [400, OVER]);
    assert.equal(await accounts('slow@oven.com'), 0);
  });

  await t.test('five tries, also when they come at once; then the right code does not help', async () => {
    const { challenge, code } = await asked('guess@oven.com');
    const replies = await Promise.all(Array.from({ length: 9 }, () => confirm(challenge, other(code))));
    assert.equal(replies.filter((r) => r.body.error === WRONG.error).length, 4);
    assert.deepEqual(answer(await confirm(challenge, code)), [400, OVER]);
    assert.equal(await accounts('guess@oven.com'), 0);
  });

  await t.test('another code ends the one before', async () => {
    const { challenge, code } = await asked('guess@oven.com');
    assert.deepEqual(answer(await resend(challenge)), [200, { sentTo: 'g••••@oven.com' }]);
    const next = await codeOf('guess@oven.com');
    if (next !== code) assert.deepEqual(answer(await confirm(challenge, code)), [400, WRONG]);
    personOf(await confirm(challenge, next));
  });

  await t.test('a partner no more between the two steps: no account and no more mail', async () => {
    const { challenge, code } = await asked('gone@oven.com');
    await partners.updateOne({ _id: 'acme|gone' }, { $set: { active: false, emails: [] } });
    const sent = mail.mails.length;
    assert.deepEqual(answer(await resend(challenge)), [403, STRANGER]);
    const late = await confirm(challenge, code);
    assert.deepEqual([...answer(late), late.headers.getSetCookie()], [403, STRANGER, []]);
    assert.equal(await accounts('gone@oven.com'), 0);
    assert.equal(mail.mails.length, sent);
  });

  await t.test('an organization that asks for an age meanwhile, and two forms for one address', async () => {
    const [young, first, second] = [await asked('young@oven.com'), await asked('twice@oven.com'), await asked('twice@oven.com')];
    const saved = await call('PUT', '/api/platform/orgs/acme/security', { as: root, body: { twoFactor: 'off', minAge: 18, version: 0 } });
    assert.equal(saved.status, 200);
    assert.deepEqual(answer(await confirm(young.challenge, young.code)), [400, { error: 'dob: Enter your date of birth' }]);
    assert.equal((await signUp('young@oven.com', { dob: '2020-01-01' })).status, 403, 'before any code');
    await call('PUT', '/api/platform/orgs/acme/security', { as: root, body: { twoFactor: 'off', minAge: 0, version: 1 } });
    personOf(await confirm(first.challenge, first.code));
    assert.deepEqual(answer(await confirm(second.challenge, second.code)), [409, { error: 'email: An account with this email already exists' }]);
    assert.equal(await accounts('twice@oven.com'), 1);
  });

  await t.test('members, also when they are a partner too, sign up in one step, and a stranger is told what it always was', async () => {
    const sent = mail.mails.length;
    for (const email of ['asha@acme.com', 'both@oven.com']) {
      await call('PUT', '/api/platform/orgs/acme/members', { as: root, body: { email, role: 'member', portals: ['crm'] } });
      assert.match(personOf(await signUp(email)).setCookie, /portal_session=/);
    }
    assert.deepEqual(answer(await signUp('stranger@oven.com')), [403, STRANGER]);
    assert.equal(mail.mails.length, sent);
  });

  await t.test('six codes an hour to one address, ten requests from one place', async () => {
    const ip = '198.51.100.250';
    const replies: Reply[] = [];
    for (let i = 0; i < 11; i++) replies.push(await signUp('many@oven.com', {}, ip));
    assert.deepEqual(replies.map((r) => r.status), [...Array(6).fill(200), ...Array(5).fill(429)]);
    assert.deepEqual([replies[6]?.body.error, replies[10]?.body.error], ['Too many codes were sent. Try again in an hour.', 'Too many requests. Try again in a few minutes.']);
    assert.equal(await db.collection('accountChallenges').countDocuments({ 'account.email': 'many@oven.com' }), 6, 'nothing waits for a code that was not sent');
  });
});

test('without email nobody can prove an address, so a partner is refused and told why', async (t) => {
  const portal = await startPortal(t, 'signupnomail', { PORTAL_ALLOWED_EMAILS: ROOT });
  if (!portal) return;
  const { call, db } = portal;
  const signUp = (email: string) => call('POST', '/api/auth/signup', { body: { name: 'Mira', email, password: PASSWORD } });
  const root = personOf(await signUp(ROOT));
  await call('POST', '/api/platform/orgs', { as: root, body: { name: 'Acme', slug: 'acme' } });
  await db.collection('platformPartners').insertOne({ org: 'acme', partner: 'p1', emails: ['mira@oven.com'], active: true, at: new Date() });
  const refused = await signUp('mira@oven.com');
  assert.deepEqual([refused.status, refused.body], [503, { error: 'email: We have to send a code to this address first, and this server cannot send email. Ask the organization that invited you.' }]);
  assert.deepEqual([await db.collection('users').countDocuments({ email: 'mira@oven.com' }), await db.collection('accountChallenges').countDocuments()], [0, 0]);
  await call('PUT', '/api/platform/orgs/acme/members', { as: root, body: { email: 'asha@acme.com', role: 'member', portals: ['crm'] } });
  personOf(await signUp('asha@acme.com'));
});
