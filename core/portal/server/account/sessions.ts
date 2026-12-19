/**
 * Where a person is signed in. Every browser and every sign-in of the mobile app has a session of its own, and ending
 * one ends it here at once. The organization portals check a token of their own (platform/sso.ts, 12 hours at most)
 * that carries the session's id, so they hear of it (and refuse it from then on) with `superadmin.sessions.revoked`:
 *
 *   { user, email, session: id | null (all of them), except: id | null, before: seconds }
 */
import type { IncomingMessage } from 'node:http';
import { ObjectId } from 'mongodb';
import { currentTokenHash, requireUserDoc, sessions, type UserDoc } from '../auth.ts';
import { queueEvent } from '../platform/events.ts';
import { describeDevice } from '../userAgent.ts';
import { HttpError } from '../validate.ts';

export const REVOKED_EVENT = 'superadmin.sessions.revoked';

type Which = { only?: ObjectId; /** The token hash of a session that stays. */ except?: string | null };

/** Ends sessions of an account and tells the portals. Answers how many ended. */
export async function endSessions(user: Pick<UserDoc, '_id' | 'email'>, { only, except }: Which = {}): Promise<number> {
  const kept = except ? await sessions().findOne({ tokenHash: except }, { projection: { _id: 1 } }) : null;
  const { deletedCount } = await sessions().deleteMany({ userId: user._id, ...(only ? { _id: only } : kept ? { _id: { $ne: kept._id } } : {}) });
  if (deletedCount > 0 || !only) {
    await queueEvent(REVOKED_EVENT, '', user.email, {
      user: user._id.toHexString(), email: user.email, session: only?.toHexString() ?? null, except: kept?._id.toHexString() ?? null, before: Math.floor(Date.now() / 1000),
    });
  }
  return deletedCount;
}

export type DeviceView = { id: string; device: string; ip: string | null; app: boolean; since: number; lastSeenAt: number; current: boolean };

export async function listDevices(req: IncomingMessage): Promise<DeviceView[]> {
  const user = await requireUserDoc(req);
  const current = currentTokenHash(req);
  const open = await sessions().find({ userId: user._id, expiresAt: { $gt: new Date() } }).sort({ lastSeenAt: -1 }).limit(100).toArray();
  return open.map((session) => ({
    id: session._id.toHexString(), device: describeDevice(session.userAgent), ip: session.ip ?? null, app: session.app === true,
    since: session.createdAt.getTime(), lastSeenAt: session.lastSeenAt.getTime(), current: session.tokenHash === current,
  })).sort((a, b) => Number(b.current) - Number(a.current));
}

/** Signs one device out. Somebody else's session is as unknown as one that does not exist. */
export async function signOutDevice(req: IncomingMessage, id: string): Promise<{ signedOut: number }> {
  const user = await requireUserDoc(req);
  const signedOut = await endSessions(user, { only: new ObjectId(id) });
  if (signedOut === 0) throw new HttpError(404, 'This device is already signed out');
  return { signedOut };
}

export async function signOutOthers(req: IncomingMessage): Promise<{ signedOut: number }> {
  return { signedOut: await endSessions(await requireUserDoc(req), { except: currentTokenHash(req) }) };
}

/** Everywhere, this browser too. */
export async function signOutEverywhere(req: IncomingMessage): Promise<{ signedOut: number }> {
  return { signedOut: await endSessions(await requireUserDoc(req)) };
}
