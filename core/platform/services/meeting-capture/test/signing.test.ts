import { createHmac } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { WINDOW_SECONDS, sign, verify } from '../src/signing.js';

/** The secret and the requests of the portal's own Rust tests (`portals/ai/server/src/notetaker/worker.rs`). */
const SECRET = '0123456789abcdef0123456789abcdef';

/**
 * Signatures made by `openssl dgst -sha256 -hmac` (a third implementation) on the exact text the Rust code signs:
 * `format!("{seconds}.{method}.{path}.{body}")`.
 */
const KNOWN = {
  start: 'sha256=2782873775d4d9baa7bffcb326ee39475fe9c41aca9570ac93ec7c14eb0a6186',
  status: 'sha256=6525ce0b2676549aae9b78387ba012b0a1c6e2008561aed16dfd3815e172c206',
  dropAudio: 'sha256=fbbd7918c9611a24340be4aa9be11ab9d2c423f6ac6bcfbdfa4c8dff3469b92d',
};

const check = (given: string, over: Partial<Parameters<typeof verify>[0]> = {}): boolean =>
  verify({ secret: SECRET, seconds: 1_000, method: 'POST', path: '/sessions', body: '{}', given, now: 1_100, ...over });

describe('the signature of the portal', () => {
  it('is the HMAC-SHA256 of <seconds>.<METHOD>.<path>.<body> with a sha256= prefix, byte for byte', () => {
    expect(sign(SECRET, 1_000, 'POST', '/sessions', '{}')).toBe(KNOWN.start);
    expect(sign(SECRET, 1_000, 'GET', '/sessions/s1', '')).toBe(KNOWN.status);
    expect(sign(SECRET, 1_000, 'DELETE', '/sessions/s1/segments/4', '')).toBe(KNOWN.dropAudio);
    const text = '1000.POST./sessions.{}';
    expect(sign(SECRET, 1_000, 'POST', '/sessions', '{}')).toBe(`sha256=${createHmac('sha256', SECRET).update(text).digest('hex')}`);
  });

  it('accepts what the Rust tests accept, and refuses what they refuse', () => {
    const signed = sign(SECRET, 1_000, 'POST', '/sessions', '{}');
    expect(check(signed)).toBe(true);
    expect(check(signed, { body: '{ }' })).toBe(false); // body changed
    expect(check(signed, { method: 'GET' })).toBe(false); // method changed
    expect(check(signed, { path: '/other' })).toBe(false); // path changed
    expect(check(signed, { now: 1_000 + WINDOW_SECONDS })).toBe(true);
    expect(check(signed, { now: 1_000 + WINDOW_SECONDS + 1 })).toBe(false); // too old
    expect(check(signed, { now: 1_000 - WINDOW_SECONDS - 1 })).toBe(false); // too new
    expect(check('sha256=zz', { now: 1_000 })).toBe(false);
    expect(check('nothing', { now: 1_000 })).toBe(false);
    expect(check('', { now: 1_000 })).toBe(false);
    expect(check('sha256=', { now: 1_000 })).toBe(false);
    expect(check(signed, { seconds: Number.NaN })).toBe(false);
    expect(check(signed.toUpperCase().replace('SHA256=', 'sha256='))).toBe(true); // hex is read either way
  });

  it('refuses a signature of another length, and a secret that is too short', () => {
    expect(check(`${sign(SECRET, 1_000, 'POST', '/sessions', '{}')}00`)).toBe(false);
    expect(check(sign(SECRET, 1_000, 'POST', '/sessions', '{}').slice(0, -2))).toBe(false);
    const weak = sign('short', 1_000, 'POST', '/sessions', '{}');
    expect(check(weak, { secret: 'short' })).toBe(false);
    expect(check(sign('x'.repeat(23), 1_000, 'POST', '/sessions', '{}'), { secret: 'x'.repeat(23) })).toBe(false);
    expect(check(sign('x'.repeat(24), 1_000, 'POST', '/sessions', '{}'), { secret: 'x'.repeat(24) })).toBe(true);
  });

  it('counts a long secret in bytes, as the portal counts it in bytes', () => {
    const secret = 'é'.repeat(12);
    expect(check(sign(secret, 1_000, 'POST', '/sessions', '{}'), { secret })).toBe(true);
  });
});
