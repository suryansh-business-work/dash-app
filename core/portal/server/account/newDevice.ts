/**
 * Tells a person by email when their account is signed in to from a device it was never used on. A browser is known by a
 * random cookie of its own that stays for 400 days (only its hash is kept, per account). Without that cookie it is
 * still known when the same kind of browser signed in from the same address in the last 90 days, so nobody gets a mail
 * for what they always did. The mobile app keeps no cookie and changes its address all day: it is known by its kind.
 */
import { randomBytes } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { ObjectId } from 'mongodb';
import { clientIp, loginEvents, sha256, type UserDoc } from '../auth.ts';
import { getDb } from '../db.ts';
import { signInUrl } from '../platform/access.ts';
import { appendCookie, readCookie } from '../platform/sso.ts';
import { cookieSecurity, PUBLIC_MODE } from '../publicMode.ts';
import { describeDevice } from '../userAgent.ts';
import { noticeSoon } from './deliver.ts';

const COOKIE = 'portal_device';
const DAY = 24 * 60 * 60_000;
const KEEP_DAYS = 400;
const HISTORY_DAYS = 90;

export type KnownDeviceDoc = { _id: string; userId: ObjectId; expiresAt: Date };
export const knownDevices = () => getDb().collection<KnownDeviceDoc>('accountDevices');

const deviceOf = (req: IncomingMessage) => describeDevice(String(req.headers['user-agent'] ?? ''));

function cookieOf(req: IncomingMessage): string | null {
  const token = readCookie(req, COOKIE);
  return token && /^[\w-]{43}$/.test(token) ? token : null;
}

const idOf = (userId: ObjectId, mark: string) => `${userId.toHexString()}|${sha256(mark)}`;

/** Writes the device down for the next time. Answers whether the account knew it already. */
async function remember(userId: ObjectId, mark: string): Promise<boolean> {
  const { matchedCount } = await knownDevices().updateOne(
    { _id: idOf(userId, mark) }, { $set: { userId, expiresAt: new Date(Date.now() + KEEP_DAYS * DAY) } }, { upsert: true },
  );
  return matchedCount === 1;
}

/** Is this the first sign-in of an account that was made for somebody? They were just told their password. */
async function firstEver(user: UserDoc): Promise<boolean> {
  if (Date.now() - user.createdAt.getTime() > HISTORY_DAYS * DAY) return false;
  return (await loginEvents().countDocuments({ userId: user._id, outcome: { $in: ['success', 'signup'] } }, { limit: 1 })) === 0;
}

/**
 * Call this when a sign-in is right and before it is written in the history. `res` is null for the mobile app;
 * `quiet` for a new account, whose first device needs no mail.
 */
export async function noteDevice(req: IncomingMessage, res: ServerResponse | null, user: UserDoc, quiet = false): Promise<void> {
  const device = deviceOf(req);
  const ip = clientIp(req);
  const token = res ? cookieOf(req) ?? randomBytes(32).toString('base64url') : `app ${device}`;
  if (res) appendCookie(res, `${COOKIE}=${token}; HttpOnly; SameSite=Strict; Path=/api/; Max-Age=${KEEP_DAYS * DAY / 1000}${cookieSecurity(PUBLIC_MODE)}`);
  const known = await remember(user._id, token);
  if (known || quiet) return;
  if (await loginEvents().findOne({ userId: user._id, outcome: { $in: ['success', 'signup'] }, ip, device }, { projection: { _id: 1 } })) return;
  if (await firstEver(user)) return;
  noticeSoon(user.email, {
    name: user.name, subject: 'New sign-in to your DashApp account',
    lines: [
      'Someone signed in to your account from a device it was not used on before.',
      `When: ${whenText(new Date(), user.formats?.timeZone)}`, `Device: ${device}${res ? '' : ' (the app)'}`, `IP address: ${ip}`,
      'If this was you, there is nothing to do.',
      'If it was not you, choose a new password now: that signs everyone out of your account. Then turn on two-step sign-in under Profile, Security.',
    ],
    button: { label: 'Secure my account', url: signInUrl().replace(/\/signin$/, '/forgot-password') },
  });
}

/** "24 Dec 2026, 15:05 (Asia/Kolkata)": in the time zone the person chose, else UTC. */
export const whenText = (at: Date, timeZone?: string): string => {
  const text = new Intl.DateTimeFormat('en-GB', { dateStyle: 'medium', timeStyle: 'short', timeZone: timeZone || 'UTC' }).format(at);
  return timeZone ? `${text} (${timeZone})` : `${text} UTC`;
};

/** After a new password no device is trusted any more, except the one it was changed on. */
export async function forgetDevices(userId: ObjectId, req?: IncomingMessage): Promise<void> {
  const token = req && cookieOf(req);
  await knownDevices().deleteMany({ userId, ...(token ? { _id: { $ne: idOf(userId, token) } } : {}) });
}
