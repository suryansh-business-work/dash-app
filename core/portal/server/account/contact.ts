/**
 * Changing the sign-in email or the phone number. A code goes to the old place and one to the new place, and both have
 * to come back: a borrowed session cannot move an account away, and nobody can claim an address that is not theirs.
 * What an email opens (memberships, super-admin) moves with it.
 */
import type { IncomingMessage, ServerResponse } from 'node:http';
import { MongoServerError } from 'mongodb';
import { currentSession, currentTokenHash, refreshSso, requireUserDoc, toPublic, users, type PublicUser, type UserDoc } from '../auth.ts';
import { emailChangeSchema } from '../authSchemas.ts';
import { queueEvent } from '../platform/events.ts';
import { followEmail } from '../platform/memberChanges.ts';
import { isPartner } from '../platform/partners.ts';
import { isEnvironmentAdmin, refreshSuperAdmins, superAdmins } from '../platform/superAdmins.ts';
import { invited, isPlatformAdmin, members, removeMember, upsertMember } from '../platform/tenants.ts';
import { PUBLIC_MODE } from '../publicMode.ts';
import { HttpError, parseInput } from '../validate.ts';
import { addCode, finish, open } from './codes.ts';
import { channelsReady, masked, noticeSoon, sendCode, sendNotice } from './deliver.ts';
import { CHANNEL_NAMES, confirmContactSchema, contactSchema, proofSchema, type Channel } from './schemas.ts';
import { endSessions } from './sessions.ts';
import { checkCurrentPassword, confirmItIsThem, twoFactorOf } from './twoFactor.ts';

export const EMAIL_CHANGED_EVENT = 'superadmin.member.email-changed';

export type ContactStarted = { challenge: string; kind: 'email' | 'phone'; oldTo: string; newTo: string };

/**
 * An address this server does not decide about stays. Which address a partner has is written in the organization's
 * Admin portal: whoever made an account with the one left behind would open the partner's page.
 */
async function assertMayLeave(user: UserDoc, field: 'email' | 'value'): Promise<void> {
  if (isEnvironmentAdmin(user.email)) throw new HttpError(409, `${field}: This address is set in the server configuration (PORTAL_ALLOWED_EMAILS). Change it there first.`);
  if (await isPartner(user.email)) throw new HttpError(409, `${field}: You are a partner of an organization with this address. Ask the organization to change it first, then change it here.`);
}

/** `POST /api/profile/contact/start`: sends both codes. Whether the new address already has an account is not told. */
export async function startContact(req: IncomingMessage, body: unknown): Promise<ContactStarted> {
  const user = await requireUserDoc(req);
  const { kind, value, ...proof } = parseInput(contactSchema, body);
  if (value === (kind === 'email' ? user.email : user.phone)) throw new HttpError(400, `value: This is already your ${kind === 'email' ? 'email address' : 'number'}`);
  if (kind === 'email') await assertMayLeave(user, 'value');
  const ready = await channelsReady();
  const channel: Channel = kind === 'email' ? 'email' : 'sms';
  // A first phone number is approved from the email address; after that from the old number.
  const [oldChannel, oldTo]: [Channel, string] = kind === 'phone' && user.phone ? ['sms', user.phone] : ['email', user.email];
  for (const need of [channel, oldChannel]) {
    if (!ready[need]) throw new HttpError(503, `value: This server cannot send codes by ${CHANNEL_NAMES[need].toLowerCase()}`);
  }
  await confirmItIsThem(req, user, proof);
  const { token, id } = await open(kind, user, { value });
  const what = kind === 'email' ? 'change the email address of your account' : `${user.phone ? 'change' : 'add'} the phone number of your account`;
  await sendCode(oldChannel, oldTo, user.name, await addCode(id, 'old'), what);
  if (kind === 'email' && (await users().countDocuments({ email: value }, { limit: 1 })) > 0) {
    // The same answer as always. Only whoever reads that mailbox learns why no code came.
    await sendNotice(value, { name: 'there', subject: 'This address already has an account', lines: ['Someone asked to use this address for another DashApp account. It already has one, so nothing was changed.', 'If that was you, sign in with this address instead.'] });
  } else {
    await sendCode(channel, value, user.name, await addCode(id, 'new'), what);
  }
  return { challenge: token, kind, oldTo: masked(oldTo), newTo: masked(value) };
}

/** Everything the old address opened opens for the new one, and no longer for the old one. */
async function moveAccess(from: string, to: string): Promise<void> {
  await followEmail(from, to);
  const rank = { member: 0, admin: 1, owner: 2 } as const;
  for (const old of await members().find({ email: from }).toArray()) {
    const there = await members().findOne({ _id: `${old.org}|${to}` });
    const role = there && rank[there.role] > rank[old.role] ? there.role : old.role;
    await upsertMember(old.org, { email: to, role, portals: [...new Set([...old.portals, ...(there?.portals ?? [])])] }, from, true);
    await queueEvent(EMAIL_CHANGED_EVENT, old.org, from, { org: old.org, from, to });
    await removeMember(old.org, from, from);
  }
  const admin = await superAdmins().findOne({ _id: from });
  if (!admin) return;
  await superAdmins().updateOne({ _id: to }, { $setOnInsert: { name: admin.name, addedBy: admin.addedBy, createdAt: admin.createdAt } }, { upsert: true });
  await superAdmins().deleteOne({ _id: from });
  await refreshSuperAdmins();
}

async function setEmail(user: UserDoc, email: string): Promise<UserDoc> {
  let updated: UserDoc | null;
  try {
    // The old address in the filter: of two changes at once, one wins.
    updated = await users().findOneAndUpdate({ _id: user._id, email: user.email }, { $set: { email, updatedAt: new Date() } }, { returnDocument: 'after' });
  } catch (error) {
    if (error instanceof MongoServerError && error.code === 11000) throw new HttpError(409, 'This address cannot be used. Choose another.');
    throw error;
  }
  if (!updated) throw new HttpError(409, 'Your account changed meanwhile. Reload and try again.');
  return updated;
}

/** `POST /api/profile/contact/confirm`: both codes are right: the change is made, other devices are signed out, both places are told. */
export async function confirmContact(req: IncomingMessage, res: ServerResponse, body: unknown): Promise<PublicUser> {
  const user = await requireUserDoc(req);
  const { kind, challenge, oldCode, newCode } = parseInput(confirmContactSchema, body);
  const { value } = await finish(challenge, kind, user, { old: oldCode, new: newCode });
  let updated: UserDoc | null;
  if (kind === 'email') {
    await assertMayLeave(user, 'value');
    updated = await setEmail(user, value);
    await moveAccess(user.email, value);
    noticeSoon(user.email, { name: user.name, subject: 'Your sign-in email was changed', lines: [`You now sign in with ${masked(value)}.`, 'If this was not you, tell your administrator now.'] });
  } else {
    updated = await users().findOneAndUpdate({ _id: user._id }, { $set: { phone: value, updatedAt: new Date() } }, { returnDocument: 'after' });
    noticeSoon(user.email, { name: user.name, subject: 'Your phone number was changed', lines: [`The number of your account is now ${masked(value)}.`, 'If this was not you, change your password now and tell your administrator.'] });
  }
  if (!updated) throw new HttpError(404, 'Account not found');
  // The old tokens carry the old address.
  await endSessions(user, { except: currentTokenHash(req) });
  const open = await currentSession(req);
  if (open) await refreshSso(res, open.user, open.session);
  return toPublic(updated);
}

/** Takes the phone number off the account, for someone who lost it: then a new one needs a code from the email only. */
export async function removePhone(req: IncomingMessage, body: unknown): Promise<PublicUser> {
  const user = await requireUserDoc(req);
  const proof = parseInput(proofSchema, body);
  if ((await twoFactorOf(user._id))?.message?.channel === 'sms') throw new HttpError(409, 'Sign-in codes go to this number. Choose another way first.');
  await confirmItIsThem(req, user, proof);
  const updated = await users().findOneAndUpdate({ _id: user._id }, { $set: { phone: null, updatedAt: new Date() } }, { returnDocument: 'after' });
  if (!updated) throw new HttpError(404, 'Account not found');
  noticeSoon(user.email, { name: user.name, subject: 'Your phone number was removed', lines: ['If this was not you, change your password now and tell your administrator.'] });
  return toPublic(updated);
}

/**
 * `PUT /api/profile/email`: with the password alone, only on a server that cannot send email. On a public server it
 * does not take an address that opens something, because nothing proves it is theirs.
 */
export async function changeEmail(req: IncomingMessage, body: unknown): Promise<PublicUser> {
  const user = await requireUserDoc(req);
  const input = parseInput(emailChangeSchema, body);
  if ((await channelsReady()).email) throw new HttpError(409, 'email: Confirm the change with the codes we send to both addresses');
  await checkCurrentPassword(req, user, input.currentPassword);
  if (input.email === user.email) throw new HttpError(400, 'email: This is already your email address');
  if (PUBLIC_MODE.origin !== null) {
    await assertMayLeave(user, 'email');
    if (isPlatformAdmin(input.email) || (await invited(input.email))) throw new HttpError(409, 'email: This address cannot be used. Choose another.');
  }
  const updated = await setEmail(user, input.email);
  await moveAccess(user.email, input.email);
  return toPublic(updated);
}
