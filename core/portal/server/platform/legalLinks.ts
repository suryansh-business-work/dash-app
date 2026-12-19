/**
 * The Terms and Privacy links of an organization. They are chosen with its brand in the Admin portal
 * (core/platform/portals/admin), which tells every brand with `admin.brand.snapshot`; the organization's login page
 * shows them. Only these two links are read: the login page has its own logo, colours and texts (loginPages.ts).
 */
import { listen, parseEvent } from './events.ts';
import { orgs, type OrgDoc } from './tenants.ts';

export const BRAND_EVENT = 'admin.brand.snapshot';
export type LegalLinks = { termsUrl: string; privacyUrl: string };
export type LegalLinksEvent = LegalLinks & { org: string; at: Date };

/** A web address people can open, or ''. */
function webAddress(value: unknown): string {
  const address = typeof value === 'string' ? value.trim() : '';
  if (address.length > 2000 || !URL.canParse(address)) return '';
  const url = new URL(address);
  return ['https:', 'http:'].includes(url.protocol) && !url.username && !url.password ? url.href : '';
}

export function parseLegalLinks(routingKey: string, body: unknown): LegalLinksEvent {
  const { orgId, occurredAt, data } = parseEvent(routingKey, body, 'admin');
  const values = data.values && typeof data.values === 'object' ? (data.values as Record<string, unknown>) : {};
  return { org: orgId, at: occurredAt, termsUrl: webAddress(values.termsUrl), privacyUrl: webAddress(values.privacyUrl) };
}

/** Keeps the newest ones. An organization that is not here gets nothing. */
export async function keepLegalLinks({ org, at, termsUrl, privacyUrl }: LegalLinksEvent): Promise<void> {
  await orgs().updateOne({ _id: org, $or: [{ legal: { $exists: false } }, { 'legal.at': { $lte: at } }] }, { $set: { legal: { termsUrl, privacyUrl, at } } });
}

export const legalLinksOf = (org: Pick<OrgDoc, 'legal'>): LegalLinks => ({ termsUrl: org.legal?.termsUrl ?? '', privacyUrl: org.legal?.privacyUrl ?? '' });

listen([BRAND_EVENT], parseLegalLinks, keepLegalLinks);
