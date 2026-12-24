/** Who made, renamed, suspended or changed an organization, and when. Lines are only added, for the super-admins to read. */
import { getDb } from '../db.ts';

export type OrgHistoryDoc = {
  org: string; at: Date;
  /** An email address, or what did it by itself. */
  by: string; what: string;
  /** The organization was deleted: a new one with the same address starts with an empty page. */
  gone?: boolean;
};
export type OrgHistoryLine = { at: number; by: string; what: string };

const SHOWN = 200;
export const orgHistory = () => getDb().collection<OrgHistoryDoc>('platformOrgHistory');

export async function logOrg(org: string, by: string, what: string): Promise<void> {
  await orgHistory().insertOne({ org, at: new Date(), by, what });
}

export async function closeHistory(org: string, by: string, name: string): Promise<void> {
  await logOrg(org, by, `Deleted ${name}`);
  await orgHistory().updateMany({ org }, { $set: { gone: true } });
}

/** The newest lines first. */
export async function listOrgHistory(org: string): Promise<OrgHistoryLine[]> {
  const lines = await orgHistory().find({ org, gone: { $exists: false } }).sort({ at: -1, _id: -1 }).limit(SHOWN).toArray();
  return lines.map(({ at, by, what }) => ({ at: at.getTime(), by, what }));
}
