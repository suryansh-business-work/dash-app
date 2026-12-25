/**
 * Access changes asked for in an organization's Admin portal (core/platform/portals/admin): invite, access, suspend,
 * restore and remove. That portal publishes `admin.member-changes.created`, and `.updated` when a waiting change is
 * taken back. Memberships live here, so every rule is checked again on this server's own data before the change is
 * applied, once, with the same code as the super-admin's pages. The membership event tells the Admin portal it is done;
 * a refusal is answered with `superadmin.member-change.updated` (`data: { org, id, status: 'refused', response }`).
 *
 * A change is written down first and applied a moment later, so one that was cancelled while RabbitMQ or this server
 * was away is never applied, and one that failed halfway is tried again.
 */
import { z } from 'zod';
import { getDb, onDbConnected } from '../db.ts';
import { sender, type Sender } from '../mailer.ts';
import { HttpError } from '../validate.ts';
import { grantAccess } from './access.ts';
import { portalIds } from './catalog.ts';
import { listen, parseRecordEvent, queueEvent } from './events.ts';
import { refreshSuperAdmins } from './superAdmins.ts';
import { isPlatformAdmin, members, orgs, removeMember, upsertMember, type MemberDoc, type Role } from './tenants.ts';

export const CHANGE_EVENTS = ['admin.member-changes.created', 'admin.member-changes.updated'] as const;
export const REFUSED_EVENT = 'superadmin.member-change.updated';
const SOURCE = 'admin';

type Change = {
  org: string; changeId: string; email: string; name: string; action: string; role: string; portals: string[];
  requestedBy: string;
  /** Who the event says did it. It has to be the person the change says asked for it. */
  actor: string;
};
export type ChangeDoc = Change & {
  _id: string; status: 'waiting' | 'working' | 'done' | 'refused' | 'cancelled'; response: string; attempts: number;
  receivedAt: Date; claimedAt?: Date; settledAt?: Date;
};
export type ChangeEvent = { kind: 'asked' | 'cancelled' | 'other'; change: Change };

/** Long enough for a "cancelled" that waits behind its "created" in the queue to arrive. */
const SETTLE_MS = 1_500;
const RETRY_MS = 30_000;
/** A change still being worked on after this long belongs to a server that stopped halfway. */
const LEASE_MS = 2 * 60_000;
const MAX_ATTEMPTS = 10;

export const memberChanges = () => getDb().collection<ChangeDoc>('platformMemberChanges');

const str = (max: number) => z.string().trim().max(max).catch('');
const address = str(254).transform((value) => value.toLowerCase());
const valuesSchema = z.object({
  email: address, name: str(200), action: str(20), status: str(20), role: str(20), requestedBy: address,
  portals: z.array(z.string().trim().toLowerCase().max(60)).max(100).catch([]),
});

/** Checks an event from the queue. Throws (and the message goes to the dead-letter queue) when it is not genuine. */
export function parseChangeEvent(routingKey: string, body: unknown): ChangeEvent {
  const { type, orgId, recordId, actor, values } = parseRecordEvent(routingKey, body, SOURCE);
  if (!(CHANGE_EVENTS as readonly string[]).includes(type)) throw new Error(`not a member change event: ${type}`);
  const { status, ...change } = valuesSchema.parse(values);
  if (!change.email || !change.action) throw new Error('a member change without an email or an action');
  const asked = type.endsWith('.created') && status === 'waiting';
  return {
    kind: asked ? 'asked' : status === 'cancelled' ? 'cancelled' : 'other',
    change: { ...change, org: orgId, changeId: recordId, actor: actor.trim().toLowerCase() },
  };
}

/** Writes a change down, or takes a waiting one back. Replays change nothing: an id is only ever written once. */
export async function receiveChange({ kind, change }: ChangeEvent): Promise<void> {
  if (kind === 'other') return;
  const _id = `${change.org}|${change.changeId}`;
  const now = new Date();
  const cancelled = { status: 'cancelled', settledAt: now } as const;
  if (kind === 'cancelled') await memberChanges().updateOne({ _id, status: 'waiting' }, { $set: cancelled });
  // A "cancelled" that overtook its "created" is kept too, so the late "created" finds it.
  await memberChanges().updateOne(
    { _id },
    { $setOnInsert: { ...change, response: '', attempts: 0, receivedAt: now, ...(kind === 'cancelled' ? cancelled : { status: 'waiting' }) } },
    { upsert: true },
  );
}

/** Someone has another address now. What was asked about them, or by them, and still waits goes with them: nobody gets out of a suspension by changing their email. */
export async function followEmail(from: string, to: string): Promise<void> {
  await memberChanges().updateMany({ email: from, status: 'waiting' }, { $set: { email: to } });
  await memberChanges().updateMany({ requestedBy: from, actor: from, status: 'waiting' }, { $set: { requestedBy: to, actor: to } });
}

/** Why a change cannot be made, in words for the people in the Admin portal. */
class Refusal extends Error {}

const isRole = (role: string): role is Role => ['owner', 'admin', 'member'].includes(role);

/** The same rules as the Admin portal (its access.rs), on this server's own memberships. */
async function checked(change: Change): Promise<{ member: MemberDoc | null; role: Role | null; portals: string[] }> {
  const { org, email, action, requestedBy } = change;
  const everyone = await members().find({ org }).toArray();
  if (!(await orgs().findOne({ _id: org }, { projection: { _id: 1 } }))) throw new Refusal('This organization does not exist.');
  if (!z.email().safeParse(email).success) throw new Refusal('This is not an email address.');
  if (!['invite', 'access', 'suspend', 'restore', 'remove'].includes(action)) throw new Refusal(`"${action}" is not a change that can be made.`);

  await refreshSuperAdmins();
  const platform = isPlatformAdmin(requestedBy);
  const asker = everyone.find((m) => m.email === requestedBy)?.role;
  if (!requestedBy || change.actor !== requestedBy) throw new Refusal('It is not clear who asked for this change.');
  if (!platform && asker !== 'owner' && asker !== 'admin') throw new Refusal(`${requestedBy} is not an owner or admin of this organization.`);
  if (requestedBy === email) throw new Refusal('You cannot change your own access. Another owner or admin has to do it.');

  const member = everyone.find((m) => m.email === email) ?? null;
  const takesAway = action === 'remove' || action === 'suspend';
  if (!takesAway && !isRole(change.role)) throw new Refusal('Choose owner, admin or member.');
  const role = takesAway ? null : (change.role as Role);
  const overOwners = platform || asker === 'owner';
  if (member?.role === 'owner' && !overOwners) throw new Refusal('Only an owner can change an owner.');
  if (role === 'owner' && !overOwners) throw new Refusal('Only an owner can make someone an owner.');
  if (member?.role === 'owner' && role !== 'owner' && !everyone.some((m) => m.role === 'owner' && m.email !== email)) {
    throw new Refusal("This is the organization's last owner. Make someone else an owner first.");
  }

  const portals = role === 'member' ? [...new Set(change.portals.filter(Boolean))].sort() : [];
  const known = new Set(portalIds());
  const unknown = portals.find((id) => !known.has(id));
  if (unknown) throw new Refusal(`There is no portal "${unknown}".`);
  if (role === 'member' && portals.length === 0) throw new Refusal('Choose at least one portal.');

  if (action === 'access' && !member) throw new Refusal('This person is not a member.');
  // The same access they already have: the change was applied before this server stopped, or by a super-admin.
  const same = member?.role === role && [...(member?.portals ?? [])].sort().join() === portals.join();
  if ((action === 'invite' || action === 'restore') && member && !same) throw new Refusal('This person is already a member.');
  return { member, role, portals };
}

async function apply(change: Change, send: Sender | null): Promise<void> {
  const { org, email, requestedBy } = change;
  const { member, role, portals } = await checked(change);
  if (role === null) {
    // A suspended person is no member until they are restored; the Admin portal keeps what they had.
    if (member) await removeMember(org, email, requestedBy);
    else await queueEvent('superadmin.member.removed', org, requestedBy, { org, email });
  } else if (change.action === 'invite' && send) {
    const name = change.name.slice(0, 80).trim() || (email.split('@')[0] ?? email);
    await grantAccess(org, { name, email, role, portals }, requestedBy, send);
  } else {
    // Without a mail server nobody could be told a temporary password: the person signs up with this email instead.
    await upsertMember(org, { email, role, portals }, requestedBy);
  }
}

async function settle(doc: ChangeDoc, send: Sender | null): Promise<void> {
  const finish = (status: 'done' | 'refused', response: string) =>
    memberChanges().updateOne({ _id: doc._id }, { $set: { status, response, settledAt: new Date() } });
  try {
    await apply(doc, send);
    await finish('done', '');
  } catch (error) {
    const told = error instanceof Refusal || (error instanceof HttpError && error.status < 500);
    if (!told && doc.attempts < MAX_ATTEMPTS) {
      await memberChanges().updateOne({ _id: doc._id }, { $set: { status: 'waiting' } });
      throw error;
    }
    // A message for a field of a form says it without the field there.
    const response = told ? (error as Error).message.replace(/^\w+: /, '') : 'This change could not be made. Ask for it again later.';
    await queueEvent(REFUSED_EVENT, doc.org, 'superadmin', { org: doc.org, id: doc.changeId, status: 'refused', response });
    await finish('refused', response);
  }
}

let busy: Promise<unknown> = Promise.resolve();

/** Applies every change that has waited `settleMs`, oldest first, one at a time. Answers how many it settled. */
export function applyWaiting(send: Sender | null = sender(), settleMs = SETTLE_MS): Promise<number> {
  const run = async () => {
    for (let settled = 0; ; settled++) {
      const now = Date.now();
      const doc = await memberChanges().findOneAndUpdate(
        { $or: [{ status: 'waiting', receivedAt: { $lte: new Date(now - settleMs) } }, { status: 'working', claimedAt: { $lt: new Date(now - LEASE_MS) } }] },
        { $set: { status: 'working', claimedAt: new Date(now) }, $inc: { attempts: 1 } },
        { sort: { receivedAt: 1, _id: 1 }, returnDocument: 'after' },
      );
      if (!doc) return settled;
      await settle(doc, send);
    }
  };
  const next = busy.catch(() => undefined).then(run);
  busy = next;
  return next;
}

function applySoon(delay = SETTLE_MS + 100): void {
  setTimeout(() => {
    applyWaiting().catch((error: unknown) => console.error('Could not apply an access change; trying again:', error instanceof Error ? error.message : error));
  }, delay).unref();
}

listen(CHANGE_EVENTS, parseChangeEvent, async (event) => {
  await receiveChange(event);
  applySoon();
});

/** Finishes what was waiting when the server stopped, and tries again what failed. */
export function startMemberChanges(): void {
  if (!process.env.PORTAL_AMQP_URL) return;
  onDbConnected(() => applySoon(0));
  setInterval(() => applySoon(0), RETRY_MS).unref();
}
