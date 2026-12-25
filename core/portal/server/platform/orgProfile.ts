/**
 * The details of an organization: its legal name, tax, address and habits, kept once here and changed by its owners
 * and admins (and super-admins). The portals get them as `profile` of `superadmin.org.upserted`.
 */
import { parseInput } from '../validate.ts';
import { manageable } from './loginPages.ts';
import { EMPTY_PROFILE, type OrgProfile } from './orgProfileRules.ts';
import { orgProfileSchema } from './orgProfileSchemas.ts';
import { bump } from './tenants.ts';

export type OrgProfileView = { org: { slug: string; name: string }; profile: OrgProfile; version: number };

const LABELS: Record<keyof OrgProfile, string> = {
  legalName: 'legal name', country: 'country', currency: 'currency', language: 'language', timeZone: 'time zone', fiscalYearStart: 'start of the year', taxSystem: 'tax system',
  taxNumber: 'tax number', registrationNumber: 'registration number', addressLine1: 'address', addressLine2: 'address', city: 'city', region: 'region', postalCode: 'postal code',
  industry: 'industry', size: 'size',
};

export async function getOrgProfile(org: string, email: string): Promise<OrgProfileView> {
  const doc = await manageable(org, email);
  return { org: { slug: org, name: doc.name }, profile: { ...EMPTY_PROFILE, ...doc.profile }, version: doc.version };
}

export async function saveOrgProfile(org: string, body: unknown, email: string): Promise<OrgProfileView> {
  await manageable(org, email);
  const { version, ...profile } = parseInput(orgProfileSchema, body);
  await bump(org, version, { profile }, email, (before) => {
    const old = { ...EMPTY_PROFILE, ...before.profile };
    // Which ones, not what they say: the history is no second place for tax numbers.
    const changed = (Object.keys(LABELS) as Array<keyof OrgProfile>).filter((key) => old[key] !== profile[key]).map((key) => LABELS[key]);
    return changed.length ? [`Changed the details: ${[...new Set(changed)].join(', ')}`] : [];
  });
  return getOrgProfile(org, email);
}
