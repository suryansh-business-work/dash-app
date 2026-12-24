/**
 * How long a sign-in lasts. The platform team sets it in the Tech portal (Settings, Authentication), which tells it with
 * `tech.sign-in-length.snapshot` (`data: { minutes: number | null }`, null: it never ends). Until then a sign-in lasts 30
 * days at most and ends after a day without use; a length that was set counts from the sign-in, used or not.
 */
import { getDb } from '../db.ts';
import { listen, parseEnvelope } from '../platform/events.ts';

export const LENGTH_EVENT = 'tech.sign-in-length.snapshot';
const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const USUAL = { longestMs: 30 * DAY, idleMs: DAY };
/** Browsers keep no cookie longer than 400 days, so that is "never". */
const LONGEST = 400 * DAY;
/** A shorter one would lock out whoever wants to change it. */
const SHORTEST = 15 * MINUTE;
const REMEMBER_MS = 30_000;

type LengthDoc = { _id: 'default'; ms: number; at: Date };
const lengths = () => getDb().collection<LengthDoc>('accountSignInLength');
let known: { value: typeof USUAL; until: number } | null = null;

export function parseLength(routingKey: string, body: unknown): { ms: number; at: Date } {
  const { data, occurredAt } = parseEnvelope(routingKey, body, 'tech');
  const { minutes } = data;
  if (minutes !== null && !(typeof minutes === 'number' && Number.isFinite(minutes) && minutes > 0)) throw new Error('invalid minutes');
  return { ms: minutes === null ? LONGEST : Math.min(LONGEST, Math.max(SHORTEST, Math.round(minutes) * MINUTE)), at: occurredAt };
}

/** Keeps the newest one. */
export async function keepLength({ ms, at }: { ms: number; at: Date }): Promise<void> {
  const now = await lengths().findOne({ _id: 'default' });
  if (!now || now.at <= at) await lengths().updateOne({ _id: 'default' }, { $set: { ms, at } }, { upsert: true });
  known = null;
}

export async function signInLength(): Promise<typeof USUAL> {
  if (known && known.until > Date.now()) return known.value;
  const doc = await lengths().findOne({ _id: 'default' });
  known = { value: doc ? { longestMs: doc.ms, idleMs: doc.ms } : USUAL, until: Date.now() + REMEMBER_MS };
  return known.value;
}

listen([LENGTH_EVENT], parseLength, keepLength);
