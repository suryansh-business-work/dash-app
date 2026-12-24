/**
 * Creating an account. Members of an organization and super-admins do it in one request. Someone who is let in only as
 * a partner also proves that the address is theirs: whoever has it opens the partner page of that organization, and the
 * organization never gave them a password. Until the right code there is no account, no session and no consent, only a
 * challenge (codes.ts) that holds the form for ten minutes, with the password as a hash.
 */
import type { IncomingMessage, ServerResponse } from 'node:http';
import { MongoServerError, ObjectId } from 'mongodb';
import { clientIp, recordLogin, startSession, toPublic, users, type PublicUser, type UserDoc } from '../auth.ts';
import { signUpSchema } from '../authSchemas.ts';
import { hashPassword } from '../password.ts';
import { invited, isOnlyPartner, isPlatformAdmin } from '../platform/tenants.ts';
import { PUBLIC_MODE, signupAllowed } from '../publicMode.ts';
import { requestLimit } from '../rateLimit.ts';
import { HttpError, parseInput } from '../validate.ts';
import { addCode, close, expired, find, finish, open } from './codes.ts';
import { channelsReady, masked, sendCode } from './deliver.ts';
import { noteDevice } from './newDevice.ts';
import { checkSignUp, recordConsent } from './policy.ts';
import { challengeSchema, confirmMessageSchema } from './schemas.ts';

export type SignUpStep = { verify: { challenge: string; sentTo: string } };

/** Codes that one IP address asks for. How many go to one address is limited in deliver.ts. */
const askLimit = requestLimit(10, 15 * 60_000, 'Too many requests. Try again in a few minutes.');

async function assertMaySignUp(email: string): Promise<void> {
  if (signupAllowed(PUBLIC_MODE, email) || isPlatformAdmin(email) || (await invited(email))) return;
  throw new HttpError(403, 'email: Sign-up on this portal is by invitation only');
}

const taken = () => new HttpError(409, 'email: An account with this email already exists');

export async function insertAccount(doc: UserDoc): Promise<void> {
  try {
    await users().insertOne(doc);
  } catch (error) {
    if (error instanceof MongoServerError && error.code === 11000) throw taken();
    throw error;
  }
}

/** The first sign-in of a new account. */
export async function enter(req: IncomingMessage, res: ServerResponse, doc: UserDoc): Promise<PublicUser> {
  await recordConsent(doc._id, clientIp(req), 'sign-up');
  await noteDevice(req, res, doc, true);
  await recordLogin(req, doc._id, 'signup');
  await startSession(req, res, doc);
  return toPublic(doc);
}

async function createAccount(req: IncomingMessage, res: ServerResponse, doc: UserDoc): Promise<PublicUser> {
  await insertAccount(doc);
  return enter(req, res, doc);
}

/** The name is not used: whoever filled in the form chose it, and the mail goes to somebody who may not know them. */
export async function codeEmail(id: string, email: string): Promise<void> {
  await sendCode('email', email, 'there', await addCode(id, 'code'), 'create your DashApp account', 'If you did not ask for it, do nothing: without the code no account is made.');
}

async function askForCode(req: IncomingMessage, doc: UserDoc): Promise<SignUpStep> {
  askLimit(clientIp(req));
  const { token, id } = await open('sign-up', doc, { account: doc });
  try {
    await codeEmail(id, doc.email);
  } catch (error) {
    await close(id);
    throw error;
  }
  return { verify: { challenge: token, sentTo: masked(doc.email) } };
}

/** `POST /api/auth/signup`: the new account, signed in, or `{ verify }` when a code is needed first. */
export async function signUp(req: IncomingMessage, res: ServerResponse, body: unknown): Promise<PublicUser | SignUpStep> {
  const input = parseInput(signUpSchema, body);
  await assertMaySignUp(input.email);
  await checkSignUp(input.email, input.dob ?? '');
  const prove = await isOnlyPartner(input.email);
  if (prove) {
    if ((await users().countDocuments({ email: input.email }, { limit: 1 })) > 0) throw taken();
    if (!(await channelsReady()).email) throw new HttpError(503, 'email: We have to send a code to this address first, and this server cannot send email. Ask the organization that invited you.');
  }
  const now = new Date();
  const doc: UserDoc = { _id: new ObjectId(), name: input.name, email: input.email, passwordHash: await hashPassword(input.password), createdAt: now, updatedAt: now, dob: input.dob || null, photoUpdatedAt: null };
  return prove ? askForCode(req, doc) : createAccount(req, res, doc);
}

/** The form that waits for its code. */
async function waiting(token: string): Promise<{ id: string; account: UserDoc }> {
  const { _id: id, account } = await find(token, 'sign-up');
  if (!account) throw expired();
  return { id, account };
}

/** `POST /api/auth/signup/send`: another code, in place of the one before. */
export async function resendSignUpCode(req: IncomingMessage, body: unknown): Promise<{ sentTo: string }> {
  const { id, account } = await waiting(parseInput(challengeSchema, body).challenge);
  askLimit(clientIp(req));
  await assertMaySignUp(account.email);
  await codeEmail(id, account.email);
  return { sentTo: masked(account.email) };
}

/** `POST /api/auth/signup/confirm`: the code is right, so the account is made, if the rules still allow it. */
export async function confirmSignUp(req: IncomingMessage, res: ServerResponse, body: unknown): Promise<PublicUser> {
  const { challenge, code } = parseInput(confirmMessageSchema, body);
  const { account } = await waiting(challenge);
  await finish(challenge, 'sign-up', account, { code });
  await assertMaySignUp(account.email);
  await checkSignUp(account.email, account.dob ?? '');
  const now = new Date();
  return createAccount(req, res, { ...account, createdAt: now, updatedAt: now });
}
