/**
 * People from outside that an organization approved as its partners in the Admin portal, which tells who may sign in
 * for a partner with `admin.partner-accounts.snapshot` (`data: { org, values: { partner, emails, active } }`). Such an
 * email may make an account and sign in. It is no member: no role, no portals, not in a list or a count. The account
 * has its own profile and one way on, the partner page of the Client portal, which keeps its own copy of who is who.
 */
import { z } from 'zod';
import { getDb } from '../db.ts';
import { appUrl } from './catalog.ts';
import { isOrgSlug, listen, parseEnvelope } from './events.ts';

export const PARTNER_EVENT = 'admin.partner-accounts.snapshot';

/** Also kept when nobody may sign in any more, so an older event that arrives late gives nothing back. */
export type PartnerDoc = { _id: string; org: string; partner: string; emails: string[]; active: boolean; at: Date };

const partners = () => getDb().collection<PartnerDoc>('platformPartners');

const address = z.string().trim().toLowerCase().max(254).pipe(z.email());

/** Checks an event from the queue: genuine, and about one partner of one organization. Only what is needed is read. */
export function parsePartner(routingKey: string, body: unknown): PartnerDoc {
  const { orgId, occurredAt, data } = parseEnvelope(routingKey, body, 'admin');
  const values = data.values && typeof data.values === 'object' ? (data.values as Record<string, unknown>) : {};
  // The organization stands in the data: no person did anything, so the event itself names none.
  const org = data.org;
  if (!isOrgSlug(org) || (orgId !== '' && orgId !== org)) throw new Error('invalid data.org');
  const { partner } = values;
  if (typeof partner !== 'string' || partner === '' || partner.length > 200) throw new Error('missing data.values.partner');
  const active = values.active === true;
  const emails = active && Array.isArray(values.emails) ? values.emails.flatMap((email) => address.safeParse(email).data ?? []) : [];
  return { _id: `${org}|${partner}`, org, partner, emails: [...new Set(emails)], active, at: occurredAt };
}

/** Keeps the newest word about a partner. An organization that is not here gets nothing. */
export async function keepPartner(doc: PartnerDoc): Promise<void> {
  if ((await getDb().collection<{ _id: string }>('platformOrgs').countDocuments({ _id: doc.org }, { limit: 1 })) === 0) return;
  await partners().updateOne({ _id: doc._id }, [{ $replaceWith: { $cond: [{ $gt: ['$at', doc.at] }, '$$ROOT', { $literal: doc }] } }], { upsert: true });
}

/** The active organizations this email is a partner of now. */
export async function partnerOrgs(email: string): Promise<Array<{ org: string; name: string }>> {
  return partners().aggregate<{ org: string; name: string }>([
    { $match: { emails: email.trim().toLowerCase(), active: true } },
    { $group: { _id: '$org' } },
    { $lookup: { from: 'platformOrgs', localField: '_id', foreignField: '_id', pipeline: [{ $match: { status: 'active' } }, { $project: { name: 1 } }], as: 'found' } },
    { $unwind: '$found' },
    { $project: { _id: 0, org: '$_id', name: '$found.name' } },
    { $sort: { name: 1 } },
  ]).toArray();
}

export const isPartner = async (email: string): Promise<boolean> => (await partnerOrgs(email)).length > 0;

/** Where partners go: one page over all the organizations they work with. */
export const partnerPage = (): string => `${appUrl('client')}/partner`;

listen([PARTNER_EVENT], parsePartner, keepPartner);
