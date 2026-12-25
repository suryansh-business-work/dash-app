import { createHash, randomBytes } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { ObjectId, type WithId } from 'mongodb';
import { passwordChangeSchema, signInSchema } from './authSchemas.ts';
import { getDb } from './db.ts';
import { DUMMY_HASH, hashPassword, verifyPassword } from './password.ts';
import { cookieSecurity, PUBLIC_MODE, requestIp } from './publicMode.ts';
import { describeDevice } from './userAgent.ts';
import { forgetDevices } from './account/newDevice.ts';
import { setupNeeded } from './account/orgSecurity.ts';
import { endSessions } from './account/sessions.ts';
import { signInLength } from './account/signInLength.ts';
import { checkCurrentPassword } from './account/twoFactor.ts';
import { seenSoon } from './platform/seen.ts';
import { NO_FORMATS, type Formats } from './account/formatRules.ts';
import { appendCookie, clearSso, issueSso, SSO_TTL_SECONDS, type SsoUser } from './platform/sso.ts';
import { isPlatformAdmin } from './platform/tenants.ts';
import { HttpError, parseInput } from './validate.ts';

export type PublicUser = { id: string; name: string; email: string; phone: string | null; dob: string | null; photoVersion: number | null; createdAt: number; /** Their own time zone and formats (account/formats.ts). */ formats: Formats };
export type UserDoc = {
  _id: ObjectId; name: string; email: string; passwordHash: string; createdAt: Date; updatedAt: Date;
  dob?: string | null; photoUpdatedAt?: Date | null;
  /** A number that was proved with a code (account/contact.ts). */
  phone?: string | null;
  formats?: Formats;
};
/** `app`: a sign-in of the mobile app, which holds a token of its own and never this session's. */
export type SessionDoc = { tokenHash: string; userId: ObjectId; createdAt: Date; lastSeenAt: Date; expiresAt: Date; userAgent: string; ip?: string; app?: boolean };
/** `code-needed`: the password was right and the second step did not follow (yet); `code-failed`: it was wrong. */
export type LoginOutcome = 'signup' | 'success' | 'failed' | 'code-needed' | 'code-failed';
export type LoginEventDoc = { userId: ObjectId; at: Date; outcome: LoginOutcome; ip: string; device: string; expiresAt: Date };

const COOKIE = 'portal_session';
const TOUCH_INTERVAL_MS = 5 * 60 * 1000;
const LOGIN_HISTORY_TTL_MS = 90 * 24 * 60 * 60 * 1000;
const WINDOW_MS = 15 * 60 * 1000;
const MAX_FAILURES_PER_ACCOUNT = 5;
const MAX_FAILURES_PER_IP = 20;

const failures = new Map<string, number[]>();

export const users = () => getDb().collection<UserDoc>('users');
export const sessions = () => getDb().collection<SessionDoc>('sessions');
export const loginEvents = () => getDb().collection<LoginEventDoc>('loginEvents');

export function toPublic(user: UserDoc): PublicUser {
  return {
    id: user._id.toHexString(), name: user.name, email: user.email, phone: user.phone ?? null, dob: user.dob ?? null,
    photoVersion: user.photoUpdatedAt ? user.photoUpdatedAt.getTime() : null, createdAt: user.createdAt.getTime(),
    formats: user.formats ?? NO_FORMATS,
  };
}

export function sha256(value: string): string {
  return createHash('sha256').update(value).digest('hex');
}

export function clientIp(req: IncomingMessage): string {
  return requestIp(PUBLIC_MODE, req.headers['x-real-ip'], req.socket.remoteAddress);
}

function recentFailures(key: string, now: number): number[] {
  const recent = (failures.get(key) ?? []).filter((t) => now - t < WINDOW_MS);
  failures.set(key, recent);
  return recent;
}

/** Limits password attempts (sign-in and reauthentication) per account and per IP address. */
export function assertNotRateLimited(ip: string, accountKey: string): void {
  const now = Date.now();
  const account = recentFailures(`a:${accountKey}`, now);
  const address = recentFailures(`i:${ip}`, now);
  if (account.length >= MAX_FAILURES_PER_ACCOUNT || address.length >= MAX_FAILURES_PER_IP) {
    const oldest = Math.min(...(account.length >= MAX_FAILURES_PER_ACCOUNT ? account : address));
    const minutes = Math.ceil((WINDOW_MS - (now - oldest)) / 60_000);
    throw new HttpError(429, `Too many attempts. Try again in ${minutes} minute${minutes === 1 ? '' : 's'}.`);
  }
}

export function recordFailure(ip: string, accountKey: string): void {
  const now = Date.now();
  for (const key of [`a:${accountKey}`, `i:${ip}`]) failures.set(key, [...recentFailures(key, now), now]);
}

/** After a new password: earlier wrong ones no longer count against the account. */
export function clearFailures(accountKey: string): void {
  failures.delete(`a:${accountKey}`);
}

export async function recordLogin(req: IncomingMessage, userId: ObjectId, outcome: LoginOutcome): Promise<ObjectId> {
  const at = new Date();
  const { insertedId } = await loginEvents().insertOne({
    userId, at, outcome, ip: clientIp(req), device: describeDevice(String(req.headers['user-agent'] ?? '')),
    expiresAt: new Date(at.getTime() + LOGIN_HISTORY_TTL_MS),
  });
  return insertedId;
}

function readCookie(req: IncomingMessage): string | null {
  for (const part of (req.headers.cookie ?? '').split(';')) {
    const [name, ...rest] = part.trim().split('=');
    if (name === COOKIE) return rest.join('=') || null;
  }
  return null;
}

/** The hash of the caller's session token, used to mark or keep the current session. */
export function currentTokenHash(req: IncomingMessage): string | null {
  const token = readCookie(req);
  return token && token.length <= 100 ? sha256(token) : null;
}

function setCookie(res: ServerResponse, token: string, maxAgeSeconds: number): void {
  appendCookie(res, `${COOKIE}=${token}; HttpOnly; SameSite=Strict; Path=/; Max-Age=${maxAgeSeconds}${cookieSecurity(PUBLIC_MODE)}`);
}

/** Writes a new session down and answers its id and token. The app's sign-ins keep only the id. */
export async function newSession(req: IncomingMessage, userId: ObjectId, ttlMs: number, { id = new ObjectId(), app = false } = {}): Promise<{ id: ObjectId; token: string }> {
  const token = randomBytes(32).toString('base64url');
  const now = new Date();
  await sessions().insertOne({
    _id: id, tokenHash: sha256(token), userId, createdAt: now, lastSeenAt: now,
    expiresAt: new Date(now.getTime() + ttlMs), userAgent: String(req.headers['user-agent'] ?? '').slice(0, 300), ip: clientIp(req), ...(app ? { app } : {}),
  });
  return { id, token };
}

export async function startSession(req: IncomingMessage, res: ServerResponse, user: UserDoc): Promise<void> {
  const { longestMs } = await signInLength();
  const { id, token } = await newSession(req, user._id, longestMs);
  setCookie(res, token, longestMs / 1000);
  await refreshSso(res, user, { _id: id, createdAt: new Date() });
}

export const ssoUser = (user: UserDoc, session: ObjectId): SsoUser => ({
  id: user._id.toHexString(), email: user.email, name: user.name, admin: isPlatformAdmin(user.email), session: session.toHexString(),
  ...(user.formats?.dateFormat ? { dateFormat: user.formats.dateFormat } : {}), ...(user.formats?.timeFormat ? { timeFormat: user.formats.timeFormat } : {}),
});

/**
 * Sets the organization portals' sign-in cookie for this person (core/platform/README.md "Sign-in"). While their
 * organization still waits for a second step the cookie is taken away instead; the answer says what is missing. It
 * never outlives the session.
 */
export async function refreshSso(res: ServerResponse, user: UserDoc, session: Pick<WithId<SessionDoc>, '_id' | 'createdAt'>) {
  const setup = await setupNeeded(user);
  if (setup) clearSso(res, PUBLIC_MODE.origin !== null);
  else {
    const left = Math.floor((session.createdAt.getTime() + (await signInLength()).longestMs - Date.now()) / 1000);
    issueSso(res, ssoUser(user, session._id), PUBLIC_MODE.origin !== null, Math.max(1, Math.min(left, SSO_TTL_SECONDS)));
    seenSoon(user.email);
  }
  return setup;
}

/** Checks an email and password (rate limited, timing-safe for unknown emails); answers the account. The caller writes the history line. */
export async function checkPassword(req: IncomingMessage, body: unknown): Promise<UserDoc> {
  const input = parseInput(signInSchema, body);
  const ip = clientIp(req);
  assertNotRateLimited(ip, input.email);
  const user = await users().findOne({ email: input.email });
  const valid = await verifyPassword(input.password, user?.passwordHash ?? DUMMY_HASH);
  if (!user || !valid) {
    recordFailure(ip, input.email);
    if (user) await recordLogin(req, user._id, 'failed');
    throw new HttpError(401, 'Email or password is incorrect');
  }
  clearFailures(input.email);
  return user;
}

/** Changes the signed-in person's password after checking the current one; their other sessions end. */
export async function changePassword(req: IncomingMessage, body: unknown): Promise<{ changed: true; signedOut: number }> {
  const user = await requireUserDoc(req);
  const input = parseInput(passwordChangeSchema, body);
  await checkCurrentPassword(req, user, input.currentPassword);
  if (input.currentPassword === input.newPassword) throw new HttpError(400, 'newPassword: Choose a password different from the current one');
  await users().updateOne({ _id: user._id }, { $set: { passwordHash: await hashPassword(input.newPassword), updatedAt: new Date() } });
  await forgetDevices(user._id, req);
  return { changed: true, signedOut: await endSessions(user, { except: currentTokenHash(req) }) };
}

export async function signOut(req: IncomingMessage, res: ServerResponse): Promise<{ signedOut: true }> {
  const open = await currentSession(req);
  if (open) await endSessions(open.user, { only: open.session._id });
  setCookie(res, '', 0);
  clearSso(res, PUBLIC_MODE.origin !== null);
  return { signedOut: true };
}

/** The caller's session and account, or null. Expires sessions after the idle or absolute timeout. */
export async function currentSession(req: IncomingMessage): Promise<{ user: UserDoc; session: WithId<SessionDoc> } | null> {
  const tokenHash = currentTokenHash(req);
  if (!tokenHash) return null;
  const now = Date.now();
  const session = await sessions().findOne({ tokenHash, expiresAt: { $gt: new Date(now) } });
  if (!session) return null;
  // The length counts for sessions that were opened before it was changed too.
  const { longestMs, idleMs } = await signInLength();
  if (now - session.lastSeenAt.getTime() > idleMs || now - session.createdAt.getTime() > longestMs) {
    await sessions().deleteOne({ tokenHash });
    return null;
  }
  if (now - session.lastSeenAt.getTime() > TOUCH_INTERVAL_MS) {
    await sessions().updateOne({ tokenHash }, { $set: { lastSeenAt: new Date(now), ip: clientIp(req) } });
  }
  const user = await users().findOne({ _id: session.userId });
  return user && { user, session };
}

export async function currentUserDoc(req: IncomingMessage): Promise<UserDoc | null> {
  return (await currentSession(req))?.user ?? null;
}

export async function currentUser(req: IncomingMessage): Promise<PublicUser | null> {
  const user = await currentUserDoc(req);
  return user ? toPublic(user) : null;
}

export async function requireUserDoc(req: IncomingMessage): Promise<UserDoc> {
  const user = await currentUserDoc(req);
  if (!user) throw new HttpError(401, 'Sign in to continue');
  return user;
}

export async function requireUser(req: IncomingMessage): Promise<PublicUser> {
  return toPublic(await requireUserDoc(req));
}
