/** "Download my data": what this server holds about an account, as JSON, without anything that could open it. */
import type { IncomingMessage } from 'node:http';
import { loginEvents, requireUserDoc, toPublic } from '../auth.ts';
import { partnerOrgs } from '../platform/partners.ts';
import { members } from '../platform/tenants.ts';
import { avatars } from '../profile.ts';
import { requestLimit } from '../rateLimit.ts';
import { HttpError, parseInput } from '../validate.ts';
import { deletionOf, type DeletionView } from './deletion.ts';
import { noticeSoon } from './deliver.ts';
import { privacyOf, type PrivacyView } from './policy.ts';
import { proofSchema } from './schemas.ts';
import { listDevices } from './sessions.ts';
import { confirmItIsThem, viewOf } from './twoFactor.ts';

const exportLimit = requestLimit(5, 60 * 60_000, 'You downloaded your data a few times already. Try again in an hour.');
const iso = (at: number | null) => (at === null ? null : new Date(at).toISOString());

export async function getPrivacy(req: IncomingMessage): Promise<PrivacyView & { deletion: DeletionView }> {
  const user = await requireUserDoc(req);
  return { ...(await privacyOf(user._id)), deletion: await deletionOf(user) };
}

/** `POST /api/profile/export`: asks for the password and the second step, because it is everything at once. */
export async function exportMyData(req: IncomingMessage, body: unknown) {
  const user = await requireUserDoc(req);
  const proof = parseInput(proofSchema, body);
  await confirmItIsThem(req, user, proof);
  exportLimit(user._id.toHexString());
  const [memberships, partnerOf, events, avatar, devices, twoFactor, privacy, deletion] = await Promise.all([
    members().find({ email: user.email }).sort({ org: 1 }).toArray(), partnerOrgs(user.email), loginEvents().find({ userId: user._id }).sort({ at: -1 }).toArray(),
    avatars().findOne({ userId: user._id }), listDevices(req), viewOf(user), privacyOf(user._id), deletionOf(user),
  ]);
  const { photoVersion: _, createdAt, ...account } = toPublic(user);
  if (!account.id) throw new HttpError(404, 'Account not found');
  noticeSoon(user.email, { name: user.name, subject: 'Your data was downloaded', lines: ['A copy of the data of your account was downloaded just now.', 'If this was not you, change your password now and tell your administrator.'] });
  return {
    format: 'dashapp-account-1', exportedAt: new Date().toISOString(),
    account: { ...account, createdAt: iso(createdAt), photo: avatar ? `data:${avatar.contentType};base64,${Buffer.from(avatar.data.buffer).toString('base64')}` : null },
    organizations: memberships.map((m) => ({ organization: m.org, role: m.role, portals: m.portals, since: m.createdAt.toISOString() })),
    partnerOf: partnerOf.map(({ org }) => org),
    twoStepSignIn: { authenticatorAppSince: iso(twoFactor.app?.since ?? null), codesBy: twoFactor.message?.channel ?? null, recoveryCodesLeft: twoFactor.recoveryLeft },
    devices: devices.map((d) => ({ device: d.device, address: d.ip, since: iso(d.since), lastSeen: iso(d.lastSeenAt) })),
    signIns: events.map((e) => ({ at: e.at.toISOString(), result: e.outcome, address: e.ip, device: e.device })),
    agreements: privacy.consents.map(({ at, ...c }) => ({ ...c, at: iso(at) })),
    deletion: deletion.request && { requestedAt: iso(deletion.request.requestedAt), dueAt: iso(deletion.request.dueAt) },
  };
}
