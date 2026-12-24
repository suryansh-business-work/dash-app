/**
 * Forgot password: an emailed link with a single-use token. Only the token's hash is stored, for 30 minutes. Asking
 * always gets the same answer, at the same speed, whether the address has an account or not. A new password ends every
 * session of the account; asking alone changes nothing, so a temporary password from an invitation keeps working.
 */
import { randomBytes } from 'node:crypto';
import type { IncomingMessage } from 'node:http';
import type { ObjectId } from 'mongodb';
import { forgetDevices } from './account/newDevice.ts';
import { endSessions } from './account/sessions.ts';
import { clearFailures, clientIp, sha256, users, type UserDoc } from './auth.ts';
import { passwordResetSchema, resetRequestSchema, RESET_MINUTES } from './authSchemas.ts';
import { PORT } from './config.ts';
import { getDb } from './db.ts';
import { sender, type Mail } from './mailer.ts';
import { hashPassword } from './password.ts';
import { renderPasswordChangedEmail, renderResetEmail } from './platform/passwordEmails.ts';
import { PUBLIC_MODE } from './publicMode.ts';
import { requestLimit } from './rateLimit.ts';
import { HttpError, parseInput } from './validate.ts';

/** `passwordMark`: the hash of the password hash it was made for, so any later password change ends the link too. */
export type PasswordResetDoc = { _id: string; userId: ObjectId; email: string; passwordMark: string; createdAt: Date; expiresAt: Date };

const QUARTER = 15 * 60_000;
const askLimit = requestLimit(10, QUARTER, 'Too many requests. Try again in a few minutes.');
const tryLimit = requestLimit(20, QUARTER, 'Too many attempts. Try again in a few minutes.');
/** Emails to one account per hour. Past it nothing is sent, and the answer stays the same. */
const MAX_PER_ACCOUNT = 3;
const HOUR = 60 * 60_000;

const resets = () => getDb().collection<PasswordResetDoc>('passwordResets');
/** The emails sent lately, per account. In memory: the collection forgets a link as soon as it is used or old. */
const sentTo = new Map<string, number[]>();

function allowed(account: string, now = Date.now()): boolean {
  if (sentTo.size > 10_000) sentTo.clear();
  const recent = (sentTo.get(account) ?? []).filter((at) => now - at < HOUR);
  if (recent.length >= MAX_PER_ACCOUNT) return false;
  sentTo.set(account, [...recent, now]);
  return true;
}

const origin = () => PUBLIC_MODE.origin ?? `http://localhost:${PORT}`;

/** Errors of mail that is sent after the answer have nobody to go to but the log, which must not hold the address. */
async function deliver(what: string, send: () => Promise<void>): Promise<void> {
  try {
    await send();
  } catch (error) {
    console.error(`Could not send the ${what} email:`, error instanceof Error ? error.message : error);
  }
}

async function sendLink(email: string, page: string, send: (mail: Mail) => Promise<void>): Promise<void> {
  const user = await users().findOne({ email });
  if (!user || !allowed(user._id.toHexString())) return;
  const token = randomBytes(32).toString('base64url');
  const now = Date.now();
  await resets().insertOne({
    _id: sha256(token), userId: user._id, email, passwordMark: sha256(user.passwordHash), createdAt: new Date(now), expiresAt: new Date(now + RESET_MINUTES * 60_000),
  });
  // After the #: browsers do not send it, so the token is in no server or proxy log.
  const mail = await renderResetEmail({ name: user.name, email, url: `${origin()}${page}#token=${token}`, minutes: RESET_MINUTES });
  await send({ to: email, ...mail });
}

/** `POST /api/auth/forgot`: `{ email, page? }`; `page` is the organization's login link the person came through. */
export async function requestPasswordReset(req: IncomingMessage, body: unknown): Promise<{ sent: true }> {
  const input = parseInput(resetRequestSchema, body);
  askLimit(clientIp(req));
  const send = sender();
  // Both answers are the same for every address.
  if (!send) throw new HttpError(503, 'This server cannot send email. Ask an administrator for a new password.');
  getDb();
  // Not awaited: how long the work takes would tell whether the account exists.
  void deliver('password reset', () => sendLink(input.email, input.page ? `/login/${input.page}/reset` : '/reset-password', send));
  return { sent: true };
}

const gone = () => new HttpError(400, 'This link has expired or was already used. Ask for a new one.');

/** `POST /api/auth/reset`: `{ token, password }`. The person then signs in with the new password. */
export async function resetPassword(req: IncomingMessage, body: unknown): Promise<{ changed: true }> {
  tryLimit(clientIp(req));
  const input = parseInput(passwordResetSchema, body);
  // Found and removed in one step, so two requests cannot both use it.
  const reset = await resets().findOneAndDelete({ _id: sha256(input.token), expiresAt: { $gt: new Date() } });
  const user = reset && (await users().findOne({ _id: reset.userId, email: reset.email }));
  if (!reset || !user || sha256(user.passwordHash) !== reset.passwordMark) throw gone();
  const set: Partial<UserDoc> = { passwordHash: await hashPassword(input.password), updatedAt: new Date() };
  // The old hash in the filter: a password changed in the meantime wins.
  const { matchedCount } = await users().updateOne({ _id: user._id, passwordHash: user.passwordHash }, { $set: set });
  if (matchedCount === 0) throw gone();
  await Promise.all([endSessions(user), forgetDevices(user._id), resets().deleteMany({ userId: user._id })]);
  clearFailures(user.email);
  const send = sender();
  if (send) void deliver('password changed', async () => send({ to: user.email, ...(await renderPasswordChangedEmail({ name: user.name, email: user.email, url: `${origin()}/forgot-password` })) }));
  return { changed: true };
}
