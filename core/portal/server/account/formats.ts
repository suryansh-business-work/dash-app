/** A person's own time zone, date and time format (Profile). In the portals their formats beat the organization's. */
import type { IncomingMessage, ServerResponse } from 'node:http';
import { z } from 'zod';
import { currentSession, refreshSso, toPublic, users, type PublicUser } from '../auth.ts';
import { isTimeZone } from '../platform/orgProfileRules.ts';
import { HttpError, parseInput } from '../validate.ts';
import { DATE_FORMATS, TIME_FORMATS } from './formatRules.ts';

export const formatsSchema = z.object({
  timeZone: z.string().refine((value) => value === '' || isTimeZone(value), 'Choose a time zone from the list'),
  dateFormat: z.enum(DATE_FORMATS, 'Choose a format from the list'),
  timeFormat: z.enum(TIME_FORMATS, 'Choose a format from the list'),
});

/** `PUT /api/profile/formats`. The portals read it from the sign-in cookie, so this browser gets a new one. */
export async function saveFormats(req: IncomingMessage, res: ServerResponse, body: unknown): Promise<PublicUser> {
  const open = await currentSession(req);
  if (!open) throw new HttpError(401, 'Sign in to continue');
  const formats = parseInput(formatsSchema, body);
  const user = await users().findOneAndUpdate({ _id: open.user._id }, { $set: { formats, updatedAt: new Date() } }, { returnDocument: 'after' });
  if (!user) throw new HttpError(404, 'Account not found');
  await refreshSso(res, user, open.session);
  return toPublic(user);
}
