/**
 * Deleting an account. Off until a super-admin allows it. The person confirms that it is them, then there are waiting
 * days in which they can take it back; after that a job removes the account, its sign-ins and its access, and tells
 * the portals. What the organizations wrote down about their work stays theirs. The last owner of an organization has
 * to hand it over first, so no organization is left without one.
 */
import type { IncomingMessage } from 'node:http';
import type { ObjectId } from 'mongodb';
import { loginEvents, requireUserDoc, users, type UserDoc } from '../auth.ts';
import { dbStatus, getDb } from '../db.ts';
import { signInUrl } from '../platform/access.ts';
import { isEnvironmentAdmin, refreshSuperAdmins, superAdmins } from '../platform/superAdmins.ts';
import { members, removeMember } from '../platform/tenants.ts';
import { avatars } from '../profile.ts';
import { HttpError, parseInput } from '../validate.ts';
import { challenges } from './codes.ts';
import { masked, noticeSoon, sendNotice } from './deliver.ts';
import { knownDevices } from './newDevice.ts';
import { consents, readPolicy } from './policy.ts';
import { deletionSchema } from './schemas.ts';
import { endSessions } from './sessions.ts';
import { confirmItIsThem, twoFactors } from './twoFactor.ts';

const DAY = 24 * 60 * 60_000;
const HOUR = 60 * 60_000;
const REMIND_DAYS = 3;
/** A deletion that was started this long ago belongs to a server that stopped halfway. */
const LEASE_MS = 10 * 60_000;

export type DeletionDoc = {
  _id: ObjectId;
  /** The address while it waits, only a hint of it afterwards. */
  email: string; reason: string;
  status: 'waiting' | 'working' | 'blocked' | 'cancelled' | 'done';
  note: string;
  requestedAt: Date; dueAt: Date; remindedAt: Date | null; claimedAt: Date | null; settledAt: Date | null;
};
export type DeletionRun = { at: Date; deleted: number; reminded: number; blocked: number; failed: number };

export const deletions = () => getDb().collection<DeletionDoc>('accountDeletions');
const runs = () => getDb().collection<DeletionRun>('accountDeletionRuns');

/** Why this account cannot go (yet), or ''. */
async function blocker(email: string): Promise<string> {
  if (isEnvironmentAdmin(email)) return 'This account is a super-admin set in the server configuration.';
  const owned = await members().find({ email, role: 'owner' }).toArray();
  for (const { org } of owned) {
    if ((await members().countDocuments({ org, role: 'owner', email: { $ne: email } }, { limit: 1 })) === 0) return `You are the only owner of "${org}". Make someone else an owner first.`;
  }
  return '';
}

export type DeletionView = { allowed: boolean; days: number; blocked: string; request: { requestedAt: number; dueAt: number; status: 'waiting' | 'blocked'; note: string } | null };

const open = (userId: ObjectId) => deletions().findOne({ _id: userId, status: { $in: ['waiting', 'blocked'] } });

export async function deletionOf(user: UserDoc): Promise<DeletionView> {
  const [policy, request, blocked] = await Promise.all([readPolicy(), open(user._id), blocker(user.email)]);
  return {
    allowed: policy.deletionOn, days: policy.deletionDays, blocked,
    request: request && { requestedAt: request.requestedAt.getTime(), dueAt: request.dueAt.getTime(), status: request.status as 'waiting' | 'blocked', note: request.note },
  };
}

/** `POST /api/profile/deletion`. */
export async function askDeletion(req: IncomingMessage, body: unknown): Promise<DeletionView> {
  const user = await requireUserDoc(req);
  const policy = await readPolicy();
  if (!policy.deletionOn) throw new HttpError(403, 'Accounts cannot be deleted here. Ask your administrator.');
  const { reason, confirmEmail, ...proof } = parseInput(deletionSchema, body);
  if (confirmEmail !== user.email) throw new HttpError(400, 'confirmEmail: Type your email address exactly');
  const blocked = await blocker(user.email);
  if (blocked) throw new HttpError(409, blocked);
  if (await open(user._id)) throw new HttpError(409, 'Your account is already waiting to be deleted');
  await confirmItIsThem(req, user, proof);
  const now = new Date();
  const dueAt = new Date(now.getTime() + policy.deletionDays * DAY);
  await deletions().replaceOne({ _id: user._id }, { email: user.email, reason, status: 'waiting', note: '', requestedAt: now, dueAt, remindedAt: null, claimedAt: null, settledAt: null }, { upsert: true });
  noticeSoon(user.email, {
    name: user.name, subject: 'Your account will be deleted', button: { label: 'Sign in to keep it', url: signInUrl() },
    lines: [`It is deleted in ${policy.deletionDays} ${policy.deletionDays === 1 ? 'day' : 'days'}. Until then you can use it, and take this back under Profile, Privacy.`, 'If this was not you, take it back and change your password now.'],
  });
  return deletionOf(user);
}

/** `DELETE /api/profile/deletion`: takes it back. Anyone who is signed in to the account may: it only keeps things. */
export async function cancelDeletion(req: IncomingMessage): Promise<DeletionView> {
  const user = await requireUserDoc(req);
  const { modifiedCount } = await deletions().updateOne({ _id: user._id, status: { $in: ['waiting', 'blocked'] } }, { $set: { status: 'cancelled', settledAt: new Date() } });
  if (modifiedCount === 0) throw new HttpError(409, 'Your account is not waiting to be deleted');
  noticeSoon(user.email, { name: user.name, subject: 'Your account stays', lines: ['You took back the request to delete your account. Nothing was removed.'] });
  return deletionOf(user);
}

// ── The job ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/** Removes the account. Every step can be repeated; the account itself goes last, so a stop halfway is finished later. */
async function erase(user: UserDoc): Promise<void> {
  for (const { org } of await members().find({ email: user.email }).toArray()) await removeMember(org, user.email, user.email);
  await superAdmins().deleteOne({ _id: user.email });
  await refreshSuperAdmins();
  await endSessions(user);
  await Promise.all([
    twoFactors().deleteOne({ _id: user._id }), challenges().deleteMany({ userId: user._id }), avatars().deleteOne({ userId: user._id }),
    loginEvents().deleteMany({ userId: user._id }), knownDevices().deleteMany({ userId: user._id }), consents().deleteMany({ userId: user._id }), getDb().collection('passwordResets').deleteMany({ userId: user._id }),
  ]);
  await users().deleteOne({ _id: user._id });
}

async function settle(doc: DeletionDoc, now: number): Promise<'deleted' | 'blocked'> {
  const user = await users().findOne({ _id: doc._id });
  const note = user ? await blocker(user.email) : '';
  if (note) {
    await deletions().updateOne({ _id: doc._id }, { $set: { status: 'blocked', note, dueAt: new Date(now + DAY) } });
    return 'blocked';
  }
  if (user) await erase(user);
  await deletions().updateOne({ _id: doc._id }, { $set: { status: 'done', note: '', email: masked(doc.email), settledAt: new Date() } });
  if (user) await sendNotice(user.email, { name: user.name, subject: 'Your account was deleted', lines: ['Your DashApp account and its sign-ins are gone. This is the last email about it.'] }).catch(() => undefined);
  return 'deleted';
}

async function remind(now: number): Promise<number> {
  let reminded = 0;
  const policy = { status: 'waiting' as const, remindedAt: null, dueAt: { $gt: new Date(now), $lte: new Date(now + REMIND_DAYS * DAY) } };
  for (;;) {
    const doc = await deletions().findOneAndUpdate(policy, { $set: { remindedAt: new Date(now) } });
    if (!doc) return reminded;
    const user = await users().findOne({ _id: doc._id });
    // Someone who asked for three days or fewer was told a moment ago.
    if (!user || doc.dueAt.getTime() - doc.requestedAt.getTime() <= REMIND_DAYS * DAY) continue;
    reminded += 1;
    noticeSoon(user.email, { name: user.name, subject: 'Your account is deleted soon', button: { label: 'Sign in to keep it', url: signInUrl() }, lines: [`It happens on ${doc.dueAt.toISOString().slice(0, 10)}. To keep your account, sign in and take the request back under Profile, Privacy.`] });
  }
}

/** Deletes what is due and reminds who is next. A run that did something leaves a line. */
export async function runDeletions(now = Date.now()): Promise<Omit<DeletionRun, 'at'>> {
  const result = { deleted: 0, reminded: await remind(now), blocked: 0, failed: 0 };
  for (;;) {
    const doc = await deletions().findOneAndUpdate(
      { $or: [{ status: { $in: ['waiting', 'blocked'] }, dueAt: { $lte: new Date(now) } }, { status: 'working', claimedAt: { $lt: new Date(now - LEASE_MS) } }] },
      { $set: { status: 'working', claimedAt: new Date(now) } }, { sort: { dueAt: 1 }, returnDocument: 'after' },
    );
    if (!doc) break;
    try {
      result[await settle(doc, now)] += 1;
    } catch (error) {
      result.failed += 1;
      console.error('Could not delete an account; trying again later:', error instanceof Error ? error.message : error);
    }
  }
  if (Object.values(result).some((n) => n > 0)) await runs().insertOne({ at: new Date(), ...result });
  return result;
}

export function startDeletions(): void {
  setInterval(() => {
    if (dbStatus().connected) runDeletions().catch((error: unknown) => console.error('The account deletion job failed:', error instanceof Error ? error.message : error));
  }, HOUR).unref();
}

export type DeletionList = {
  requests: Array<{ email: string; reason: string; status: DeletionDoc['status']; note: string; requestedAt: number; dueAt: number; settledAt: number | null }>;
  runs: Array<Omit<DeletionRun, 'at'> & { at: number }>;
};

/** For super-admins: who is waiting, what was done, and the last runs of the job. */
export async function listDeletions(): Promise<DeletionList> {
  const [docs, last] = await Promise.all([deletions().find().sort({ requestedAt: -1 }).limit(200).toArray(), runs().find().sort({ at: -1 }).limit(20).toArray()]);
  return {
    requests: docs.map((d) => ({ email: d.email, reason: d.reason, status: d.status, note: d.note, requestedAt: d.requestedAt.getTime(), dueAt: d.dueAt.getTime(), settledAt: d.settledAt?.getTime() ?? null })),
    runs: last.map(({ at, deleted, reminded, blocked, failed }) => ({ at: at.getTime(), deleted, reminded, blocked, failed })),
  };
}
