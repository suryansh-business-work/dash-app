/** A person's own time zone and formats, over HTTP against the real server. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { personOf, startPortal } from '../testing.ts';
import { whenText } from './newDevice.ts';

const claimsOf = (setCookie: string) => JSON.parse(Buffer.from(/dashapp_sso=[^.]+\.([^.]+)/.exec(setCookie)?.[1] ?? '', 'base64url').toString() || 'null') as Record<string, unknown> | null;

test('a mail says the time in the zone of the person, else in UTC', () => {
  const at = new Date('2026-12-24T20:30:00Z');
  assert.equal(whenText(at), '24 Dec 2026, 20:30 UTC');
  assert.equal(whenText(at, ''), '24 Dec 2026, 20:30 UTC');
  assert.equal(whenText(at, 'Asia/Kolkata'), '25 Dec 2026, 02:00 (Asia/Kolkata)');
});

test('formats: saved for the person, and told to the portals with a new sign-in token', async (t) => {
  const portal = await startPortal(t, 'formats', { PORTAL_ALLOWED_EMAILS: 'root@dashapp.cloud' });
  if (!portal) return;
  const { call } = portal;
  const signedUp = await call('POST', '/api/auth/signup', { body: { name: 'Root', email: 'root@dashapp.cloud', password: 'correct horse battery' } });
  const root = personOf(signedUp);
  assert.equal(claimsOf(root.setCookie)?.dfm, undefined);
  const chosen = { timeZone: 'Asia/Kolkata', dateFormat: 'yyyy-MM-dd', timeFormat: 'HH:mm' };
  const saved = await call('PUT', '/api/profile/formats', { as: root, body: chosen });
  assert.deepEqual(saved.body.formats, chosen);
  const claims = claimsOf(personOf(saved).setCookie);
  assert.deepEqual([claims?.dfm, claims?.tfm, claims?.sid], ['yyyy-MM-dd', 'HH:mm', claimsOf(root.setCookie)?.sid]);
  assert.deepEqual((await call('GET', '/api/auth/me', { as: root })).body.user.formats, chosen);
  // The name is saved by another form, which leaves the formats alone.
  assert.deepEqual((await call('PUT', '/api/profile', { as: root, body: { name: 'Root R', dob: '' } })).body.formats, chosen);
  assert.match((await call('PUT', '/api/profile/formats', { as: root, body: { ...chosen, dateFormat: '<b>' } })).body.error, /^dateFormat: Choose a format/);
  assert.equal((await call('PUT', '/api/profile/formats', { body: chosen })).status, 401);
});
