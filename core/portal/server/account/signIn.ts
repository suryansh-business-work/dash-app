/**
 * Signing in: the password, then the second step when the person turned it on. Between the two there is no session,
 * only a challenge that lasts ten minutes. Without a second step everything is as it always was: one request.
 */
import type { IncomingMessage, ServerResponse } from 'node:http';
import { ObjectId } from 'mongodb';
import { z } from 'zod';
import {
  assertNotRateLimited, checkPassword, clearFailures, clientIp, loginEvents, newSession, recordFailure, recordLogin, sha256, ssoUser, startSession, toPublic, users,
  type LoginOutcome, type PublicUser, type UserDoc,
} from '../auth.ts';
import { seenSoon } from '../platform/seen.ts';
import { signToken, SSO_TTL_SECONDS } from '../platform/sso.ts';
import { noteDevice } from './newDevice.ts';
import { signInLength } from './signInLength.ts';
import { isPlatformAdmin } from '../platform/tenants.ts';
import { HttpError, parseInput } from '../validate.ts';
import { challenges, close, expired, find, open, type ChallengeDoc } from './codes.ts';
import { setupNeeded } from './orgSecurity.ts';
import { challengeSchema, secondStepSchema, type Method } from './schemas.ts';
import { isOn, methodsOf, prove, sendSecondStep, twoFactorOf, type TwoFactorDoc } from './twoFactor.ts';

export type SecondStep = { twoFactor: { challenge: string; methods: Method[]; channel: ReturnType<typeof methodsOf>['channel'] } };

const settle = (doc: Pick<ChallengeDoc, 'eventId'>, outcome: LoginOutcome) => (doc.eventId ? loginEvents().updateOne({ _id: doc.eventId }, { $set: { outcome } }) : null);

/** `POST /api/auth/signin`: the signed-in person, or `{ twoFactor }` when a code is needed first. */
export async function signIn(req: IncomingMessage, res: ServerResponse, body: unknown): Promise<PublicUser | SecondStep> {
  return passed(req, res, await checkPassword(req, body));
}

/** What follows once somebody showed who they are, by the password or by Google: the second step, or the session. */
export async function passed(req: IncomingMessage, res: ServerResponse, user: UserDoc): Promise<PublicUser | SecondStep> {
  const doc = await twoFactorOf(user._id);
  if (!isOn(doc)) {
    await noteDevice(req, res, user);
    await recordLogin(req, user._id, 'success');
    await startSession(req, res, user);
    return toPublic(user);
  }
  const { token } = await open('sign-in', user, { eventId: await recordLogin(req, user._id, 'code-needed') });
  return { twoFactor: { challenge: token, ...methodsOf(doc, user) } };
}

/** The account of a challenge, while its password is still the one that was checked and the second step is still on. */
async function accountOf(challenge: ChallengeDoc): Promise<{ user: UserDoc; doc: TwoFactorDoc }> {
  const user = await users().findOne({ _id: challenge.userId });
  const doc = user && (await twoFactorOf(user._id));
  if (!user || !isOn(doc) || sha256(user.passwordHash) !== challenge.mark) throw expired();
  return { user, doc };
}

/** Checks the code, with the same limits per address as the password has (the limit per account is in [prove]). */
async function checkCode(req: IncomingMessage, user: UserDoc, doc: TwoFactorDoc, method: Method, code: string, challenge?: string): Promise<void> {
  const ip = clientIp(req);
  const key = `code:${user._id.toHexString()}:${ip}`;
  assertNotRateLimited(ip, key);
  try {
    await prove(doc, method, code, challenge);
  } catch (error) {
    if (error instanceof HttpError && error.status === 400) recordFailure(ip, key);
    throw error;
  }
  clearFailures(key);
}

/** `POST /api/auth/two-factor/send`: sends the code of this sign-in to the channel the person chose. */
export async function sendSignInCode(body: unknown): Promise<{ sentTo: string }> {
  const challenge = await find(parseInput(challengeSchema, body).challenge, 'sign-in');
  const { user, doc } = await accountOf(challenge);
  return sendSecondStep(user, doc, challenge._id, 'sign in');
}

/** `POST /api/auth/two-factor`: finishes the sign-in. */
export async function finishSignIn(req: IncomingMessage, res: ServerResponse, body: unknown): Promise<PublicUser> {
  const input = parseInput(secondStepSchema, body);
  const challenge = await find(input.challenge, 'sign-in');
  const { user, doc } = await accountOf(challenge);
  try {
    await checkCode(req, user, doc, input.method, input.code, challenge._id);
  } catch (error) {
    await settle(challenge, 'code-failed');
    throw error;
  }
  // Of two requests with two right codes, one signs in.
  if (!(await close(challenge._id))) throw expired();
  await noteDevice(req, res, user);
  await settle(challenge, 'success');
  await startSession(req, res, user);
  return toPublic(user);
}

const appCodeSchema = z.object({ code: z.string().trim().max(40).default('') });

/**
 * The app has one form: without a code it is told (401) to ask for one, and a code by message is sent if that is what
 * the person uses. A recovery code goes in the same field.
 */
async function appSecondStep(req: IncomingMessage, user: UserDoc, doc: TwoFactorDoc, code: string): Promise<void> {
  if (!code) {
    await recordLogin(req, user._id, 'code-needed');
    if (doc.app) throw new HttpError(401, 'code: Enter the code from your authenticator app');
    const { sentTo } = await sendSecondStep(user, doc, (await open('app', user)).id, 'sign in to the app');
    throw new HttpError(401, `code: Enter the code we sent to ${sentTo}`);
  }
  const digits = /^\d{3}\s?\d{3}$/.test(code);
  const sent = digits && !doc.app ? await challenges().findOne({ userId: user._id, purpose: 'app', mark: sha256(user.passwordHash) }, { sort: { createdAt: -1 } }) : null;
  try {
    await checkCode(req, user, doc, digits ? (doc.app ? 'app' : 'message') : 'recovery', code, sent?._id);
  } catch (error) {
    await recordLogin(req, user._id, 'code-failed');
    throw error;
  }
}

/**
 * `POST /api/auth/token`: the mobile app's sign-in with an email, a password and, when the account asks for it, a
 * code. Answers the portals' sign-in token (the same Ed25519 JWT as the SSO cookie, 12 hours at most) for the app to send as
 * `Authorization: Bearer`.
 */
export async function issueAppToken(req: IncomingMessage, body: unknown) {
  const user = await checkPassword(req, body);
  const doc = await twoFactorOf(user._id);
  if (isOn(doc)) await appSecondStep(req, user, doc, parseInput(appCodeSchema, body).code);
  if (await setupNeeded(user)) throw new HttpError(403, 'Your organization asks for two-step sign-in. Sign in with a browser once to set it up.');
  const now = Math.floor(Date.now() / 1000);
  const id = new ObjectId();
  const ttl = Math.min(SSO_TTL_SECONDS, (await signInLength()).longestMs / 1000);
  const token = signToken(ssoUser(user, id), now, ttl);
  if (!token) throw new HttpError(503, 'Sign-in for the app is not set up on this server yet');
  await newSession(req, user._id, ttl * 1000, { id, app: true });
  await noteDevice(req, null, user);
  await recordLogin(req, user._id, 'success');
  seenSoon(user.email);
  return { token, expiresAt: now + ttl, user: { email: user.email, name: user.name, admin: isPlatformAdmin(user.email) } };
}
