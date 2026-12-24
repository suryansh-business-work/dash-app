/**
 * Short-lived things that wait for a code: the second step of a sign-in, coming back from Google, a new email address, a phone number, the new
 * account of a partner or of a company. The person holds a random token, the database only its hash; codes are stored as keyed hashes.
 * A challenge takes a few tries, belongs to one purpose and one account, and is gone after use, after any password
 * change, and when it expires.
 */
import { randomBytes, randomInt, timingSafeEqual } from 'node:crypto';
import type { ObjectId } from 'mongodb';
import { sha256, type UserDoc } from '../auth.ts';
import { getDb } from '../db.ts';
import { keyedHash } from '../secrets.ts';
import { HttpError } from '../validate.ts';
import { CHALLENGE_MINUTES } from './schemas.ts';

export type Purpose = 'sign-in' | 'app' | 'confirm' | 'message' | 'email' | 'phone' | 'sign-up' | 'company' | 'google';
export type ChallengeDoc = {
  _id: string; purpose: Purpose; userId: ObjectId;
  /** The hash of the password hash it was made under, so a new password ends it. */
  mark: string;
  triesLeft: number;
  /** Keyed hashes of the codes that were sent, by name. */
  codes: Record<string, string>;
  /** What becomes true when the codes are right: the new address, number or channel. */
  value: string;
  /** The account that is made when the code is right (signUp.ts, companySignUp.ts). It is nowhere else until then. */
  account?: UserDoc;
  /** The line in the sign-in history that this sign-in finishes. */
  eventId?: ObjectId;
  createdAt: Date; expiresAt: Date;
};

const TRIES = 5;
export const challenges = () => getDb().collection<ChallengeDoc>('accountChallenges');

/** One text for everything that can be wrong with a code, so the answer tells nobody which part was right. */
export const WRONG_CODE = 'code: The code is not right, or it was already used';
export const expired = () => new HttpError(400, 'This took too long or was already finished. Start again.');

/** Six digits, every one equally likely. */
export const newCode = (): string => String(randomInt(1_000_000)).padStart(6, '0');
const hashOf = (id: string, name: string, code: string) => keyedHash(`code ${name} ${id}`, code);

export async function open(purpose: Purpose, user: UserDoc, extra: Partial<Pick<ChallengeDoc, 'value' | 'eventId' | 'account'>> = {}): Promise<{ token: string; id: string }> {
  const token = randomBytes(32).toString('base64url');
  const now = Date.now();
  const id = sha256(token);
  await challenges().insertOne({
    _id: id, purpose, userId: user._id, mark: sha256(user.passwordHash), triesLeft: TRIES, codes: {}, value: '', ...extra,
    createdAt: new Date(now), expiresAt: new Date(now + CHALLENGE_MINUTES * 60_000),
  });
  return { token, id };
}

/** Makes a new code for a challenge, in place of one sent before. The caller sends it. */
export async function addCode(id: string, name: string): Promise<string> {
  const code = newCode();
  await challenges().updateOne({ _id: id }, { $set: { [`codes.${name}`]: hashOf(id, name, code) } });
  return code;
}

export async function find(token: string, purpose: Purpose): Promise<ChallengeDoc> {
  const doc = await challenges().findOne({ _id: sha256(token), purpose, expiresAt: { $gt: new Date() } });
  if (!doc) throw expired();
  return doc;
}

/** Ends a challenge. False: somebody else just did, so this caller must not go on. */
export async function close(id: string): Promise<boolean> {
  return (await challenges().deleteOne({ _id: id })).deletedCount === 1;
}

/** Whether a typed code is the one that was sent. Compared in constant time; a name without a code never matches. */
export function codeMatches(doc: ChallengeDoc, name: string, typed: string): boolean {
  const right = Buffer.from(doc.codes[name] ?? '0'.repeat(64));
  return timingSafeEqual(right, Buffer.from(hashOf(doc._id, name, typed))) && name in doc.codes;
}

/**
 * Finishes a challenge whose codes (`{ name: typed }`) must all be right. Every call costs a try, taken before the
 * codes are looked at, so many requests at once do not get more tries.
 */
export async function finish(token: string, purpose: Purpose, user: UserDoc, typed: Record<string, string>): Promise<ChallengeDoc> {
  const doc = await challenges().findOneAndUpdate(
    { _id: sha256(token), purpose, userId: user._id, mark: sha256(user.passwordHash), expiresAt: { $gt: new Date() }, triesLeft: { $gt: 0 } },
    { $inc: { triesLeft: -1 } }, { returnDocument: 'after' },
  );
  if (!doc) throw expired();
  const right = Object.entries(typed).map(([name, code]) => codeMatches(doc, name, code)).every(Boolean);
  if (!right) {
    if (doc.triesLeft > 0) throw new HttpError(400, Object.keys(typed).length === 1 ? WRONG_CODE : 'The codes are not right. Check both and try again.');
    await close(doc._id);
    throw expired();
  }
  if (!(await close(doc._id))) throw expired();
  return doc;
}
