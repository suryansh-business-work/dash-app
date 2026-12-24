/**
 * Client organizations and who may open which portal in them (core/platform/README.md "Sign-in"). The super-admin is
 * the source of truth; every change is sent to the portals as an event.
 *
 * Platform admins are the PORTAL_ALLOWED_EMAILS plus the super-admins added on the Super-admins page (everyone on a
 * local, non-public super-admin). They manage every
 * organization. Members are invited by email: they can sign up with that email and open the portals they were given
 * (owners and admins of an organization open all of them). Partners of an organization (partners.ts) can sign up too and
 * are no members.
 */
import { MongoServerError } from 'mongodb';
import { z } from 'zod';
import { getDb } from '../db.ts';
import { PUBLIC_MODE } from '../publicMode.ts';
import { HttpError, parseInput } from '../validate.ts';
import { isAddedAdmin } from './adminSet.ts';
import { appUrl, catalog, portalIds } from './catalog.ts';
import { onSnapshotRequest, queueEvent } from './events.ts';
import { readImage, type StoredImage } from './imageFile.ts';
import { loginPages } from './loginPageStore.ts';
import { closeHistory, logOrg } from './orgHistory.ts';
import type { OrgProfile } from './orgProfileRules.ts';
import { isPartner, partnerPage } from './partners.ts';
import { ended, openedBy, payingOnline, type Subscription } from './planRules.ts';

export type OrgDoc = {
  _id: string; name: string; status: 'active' | 'suspended'; version: number;
  logo: StoredImage | null; createdAt: Date; updatedAt: Date; createdBy: string;
  /** Its Terms and Privacy pages, as the Admin portal last told them (legalLinks.ts). */
  legal?: { termsUrl: string; privacyUrl: string; at: Date };
  /** Who it is in law, its tax and its habits (orgProfile.ts). */
  profile?: OrgProfile;
  /** Its plan (plans.ts). Without one it has no limits. */
  subscription?: Subscription | null;
};
export type Role = 'owner' | 'admin' | 'member';
export type MemberDoc = {
  _id: string; org: string; email: string; role: Role; portals: string[]; version: number;
  invitedBy: string; createdAt: Date; updatedAt: Date;
};

export const orgs = () => getDb().collection<OrgDoc>('platformOrgs');
export const members = () => getDb().collection<MemberDoc>('platformMembers');

export const LOGO_TYPES = ['image/png', 'image/jpeg', 'image/webp'] as const;
export const LOGO_MAX_BYTES = 256 * 1024;

/**
 * Super-admins are one role with one set of data: every one of them sees and manages every organization, app,
 * integration and request. Nothing is filtered by which super-admin made it.
 */
export function isPlatformAdmin(email: string): boolean {
  return PUBLIC_MODE.origin === null || PUBLIC_MODE.allowedEmails.has(email.trim().toLowerCase()) || isAddedAdmin(email);
}

export function requirePlatformAdmin(email: string): void {
  if (!isPlatformAdmin(email)) throw new HttpError(403, 'Only platform administrators can do this');
}

/** Is this email in this organization, or in any? Its partners are not. */
export async function isMember(email: string, org?: string): Promise<boolean> {
  return (await members().countDocuments({ email: email.trim().toLowerCase(), ...(org ? { org } : {}) }, { limit: 1 })) > 0;
}

/** May this email sign up? Invited people, and partners an organization approved. (Platform admins may as well.) */
export async function invited(email: string): Promise<boolean> {
  return (await isMember(email)) || isPartner(email);
}

/** An account that only its partner page opens: what is for people of an organization is not for it. */
export async function isOnlyPartner(email: string): Promise<boolean> {
  return !isPlatformAdmin(email) && !(await isMember(email)) && isPartner(email);
}

const slugSchema = z.string().trim().toLowerCase().regex(/^[a-z0-9][a-z0-9-]{0,38}[a-z0-9]$/, 'Use 2–40 lowercase letters, digits and dashes');
const nameSchema = z.string().trim().min(2, 'Use at least 2 characters').max(80, 'Use at most 80 characters');
const createSchema = z.object({ name: nameSchema, slug: slugSchema });
const updateSchema = z.object({ name: nameSchema, status: z.enum(['active', 'suspended']), version: z.number().int().min(1) });
const logoSchema = z.object({ mime: z.enum(LOGO_TYPES), data: z.string().max(Math.ceil(LOGO_MAX_BYTES / 3) * 4 + 4) });
const memberSchema = z.object({
  email: z.string().trim().toLowerCase().email('Enter an email address').max(254),
  role: z.enum(['owner', 'admin', 'member']),
  portals: z.array(z.string()).max(50),
});

export type OrgView = {
  slug: string; name: string; status: string; version: number; hasLogo: boolean; logoUrl: string | null;
  memberCount: number; createdAt: number; updatedAt: number;
};

function orgView(o: OrgDoc, memberCount = 0): OrgView {
  return {
    slug: o._id, name: o.name, status: o.status, version: o.version, hasLogo: Boolean(o.logo),
    logoUrl: o.logo ? `/api/platform/orgs/${o._id}/logo?v=${o.version}` : null,
    memberCount, createdAt: o.createdAt.getTime(), updatedAt: o.updatedAt.getTime(),
  };
}

function memberView(m: MemberDoc) {
  return { email: m.email, role: m.role, portals: m.portals, version: m.version, invitedBy: m.invitedBy, createdAt: m.createdAt.getTime(), updatedAt: m.updatedAt.getTime() };
}

/** What the portals hold an organization to; the people are counted here. */
function planEvent({ name, limits, endsAt }: Subscription) {
  return { name, portals: limits.portals, endsAt: endsAt?.toISOString() ?? null, aiMonthlyUsd: limits.aiMonthlyUsd };
}

/** `profile` and `plan` came later: a portal that does not know them takes the rest, and an older one of this server sent none. */
function orgEvent(o: OrgDoc) {
  return {
    slug: o._id, name: o.name, status: o.status, version: o.version,
    logo: o.logo ? { mime: o.logo.mime, data: Buffer.from(o.logo.data.buffer).toString('base64') } : null, profile: o.profile ?? null,
    plan: o.subscription ? planEvent(o.subscription) : null,
  };
}

function memberEvent(m: MemberDoc) {
  return { org: m.org, email: m.email, role: m.role, portals: m.portals, version: m.version };
}

async function findOrg(slug: string): Promise<OrgDoc> {
  const org = await orgs().findOne({ _id: slug });
  if (!org) throw new HttpError(404, 'No such organization');
  return org;
}

export async function listOrgs() {
  const [all, counts] = await Promise.all([
    orgs().find({}, { projection: { 'logo.data': 0 } }).sort({ name: 1 }).toArray(),
    members().aggregate<{ _id: string; n: number }>([{ $group: { _id: '$org', n: { $sum: 1 } } }]).toArray(),
  ]);
  const count = new Map(counts.map((c) => [c._id, c.n]));
  return all.map((o) => orgView(o, count.get(o._id) ?? 0));
}

export async function getOrg(slug: string) {
  const org = await findOrg(slug);
  return { ...orgView(org, await members().countDocuments({ org: slug })), members: (await members().find({ org: slug }).sort({ email: 1 }).toArray()).map(memberView) };
}

/** `subscription`: the plan it starts with (companySignUp.ts); a super-admin gives one afterwards. */
export async function createOrg(body: unknown, actor: string, subscription: Subscription | null = null) {
  const input = parseInput(createSchema, body);
  const now = new Date();
  const doc: OrgDoc = { _id: input.slug, name: input.name, status: 'active', version: 1, logo: null, createdAt: now, updatedAt: now, createdBy: actor, ...(subscription ? { subscription } : {}) };
  try {
    await orgs().insertOne(doc);
  } catch (error) {
    if (error instanceof MongoServerError && error.code === 11000) throw new HttpError(409, 'slug: Another organization already uses this address');
    throw error;
  }
  await logOrg(doc._id, actor, subscription ? `Signed up as ${doc.name}, with a trial of the ${subscription.name} plan` : `Created ${doc.name}`);
  await queueEvent('superadmin.org.upserted', doc._id, actor, orgEvent(doc));
  return orgView(doc);
}

/** Changes an organization that nobody changed since `version`. `what` says it for the history, from how it was. */
export async function bump(slug: string, version: number, set: Partial<OrgDoc>, actor: string, what: (before: OrgDoc) => string[]) {
  const before = await findOrg(slug);
  const stale = new HttpError(409, 'Someone else changed this organization. Reload and try again.');
  if (before.version !== version) throw stale;
  const updated = await orgs().findOneAndUpdate(
    { _id: slug, version },
    { $set: { ...set, updatedAt: new Date() }, $inc: { version: 1 } },
    { returnDocument: 'after' },
  );
  if (!updated) throw stale;
  for (const line of what(before)) await logOrg(slug, actor, line);
  await queueEvent('superadmin.org.upserted', slug, actor, orgEvent(updated));
  return orgView(updated, await members().countDocuments({ org: slug }));
}

export async function updateOrg(slug: string, body: unknown, actor: string) {
  const input = parseInput(updateSchema, body);
  return bump(slug, input.version, { name: input.name, status: input.status }, actor, (before) => [
    ...(before.name === input.name ? [] : [`Renamed from ${before.name} to ${input.name}`]),
    ...(before.status === input.status ? [] : [input.status === 'active' ? 'Made active again' : 'Suspended']),
  ]);
}

export async function setLogo(slug: string, body: unknown, actor: string) {
  const input = parseInput(logoSchema, body);
  const image = readImage(input, LOGO_MAX_BYTES, 'Use a PNG, JPEG or WebP logo up to 256 KB');
  const org = await findOrg(slug);
  return bump(slug, org.version, { logo: image }, actor, () => ['Changed the logo']);
}

export async function removeLogo(slug: string, actor: string) {
  const org = await findOrg(slug);
  return bump(slug, org.version, { logo: null }, actor, () => ['Removed the logo']);
}

export async function logo(slug: string): Promise<{ mime: string; bytes: Buffer } | null> {
  const org = await orgs().findOne({ _id: slug }, { projection: { logo: 1 } });
  return org?.logo ? { mime: org.logo.mime, bytes: Buffer.from(org.logo.data.buffer) } : null;
}

export async function deleteOrg(slug: string, confirm: unknown, actor: string) {
  const org = await findOrg(slug);
  if (parseInput(z.object({ confirmName: z.string() }), confirm).confirmName !== org.name) {
    throw new HttpError(400, 'confirmName: Type the organization name exactly to delete it');
  }
  if (payingOnline(org.subscription)) throw new HttpError(409, 'It pays its plan online. Cancel that on its plan page first, so it is not charged any more.');
  await members().deleteMany({ org: slug });
  await loginPages().deleteOne({ _id: slug });
  await getDb().collection('platformPortalLooks').deleteMany({ org: slug });
  await getDb().collection<{ _id: string }>('platformOrgSecurity').deleteOne({ _id: slug });
  await getDb().collection('platformMemberChanges').deleteMany({ org: slug });
  await getDb().collection('platformPartners').deleteMany({ org: slug });
  await orgs().deleteOne({ _id: slug });
  // What was paid stays, but not for the next organization with this address.
  for (const name of ['platformCheckouts', 'platformPayments']) await getDb().collection(name).updateMany({ org: slug }, { $set: { gone: true } });
  await closeHistory(slug, actor, org.name);
  await queueEvent('superadmin.org.deleted', slug, actor, { slug });
  return { deleted: slug };
}

/** Refuses one more person, or a portal they did not have, that the plan of the organization does not allow. */
async function checkPlan(org: OrgDoc, before: MemberDoc | null, portals: string[], moving: boolean): Promise<void> {
  const plan = org.subscription;
  if (!plan) return;
  const { seats } = plan.limits;
  if (!before && !moving && seats !== null && (await members().countDocuments({ org: org._id })) >= seats) {
    throw new HttpError(409, `email: The ${plan.name} plan is for ${seats} ${seats === 1 ? 'person' : 'people'}, and all places are taken. Remove someone or change the plan.`);
  }
  const outside = portals.filter((id) => plan.limits.portals?.includes(id) === false && !before?.portals.includes(id));
  if (outside.length && !moving) throw new HttpError(409, `portals: Not in the ${plan.name} plan: ${outside.join(', ')}. Choose other portals or change the plan.`);
}

/** `moving`: the same person under a new address, whose old one is removed after this. */
export async function upsertMember(slug: string, body: unknown, actor: string, moving = false) {
  const org = await findOrg(slug);
  const input = parseInput(memberSchema, body);
  const known = new Set(portalIds());
  const unknown = input.portals.filter((p) => !known.has(p));
  if (unknown.length) throw new HttpError(400, `portals: Unknown portal ${unknown.join(', ')}`);
  const now = new Date();
  const portals = input.role === 'member' ? [...new Set(input.portals)].sort() : [];
  const before = await members().findOne({ _id: `${slug}|${input.email}` });
  await checkPlan(org, before, portals, moving);
  const doc = await members().findOneAndUpdate(
    { _id: `${slug}|${input.email}` },
    {
      $set: { org: slug, email: input.email, role: input.role, portals, updatedAt: now },
      $inc: { version: 1 },
      $setOnInsert: { invitedBy: actor, createdAt: now },
    },
    { upsert: true, returnDocument: 'after' },
  );
  if (!doc) throw new HttpError(500, 'Could not save the member');
  const role = `${doc.role}${doc.portals.length ? ` (${doc.portals.join(', ')})` : ''}`;
  if (!before) await logOrg(slug, actor, `Added ${doc.email} as ${role}`);
  else if (before.role !== doc.role || before.portals.join() !== doc.portals.join()) await logOrg(slug, actor, `Changed ${doc.email} to ${role}`);
  await queueEvent('superadmin.member.upserted', slug, actor, memberEvent(doc));
  return memberView(doc);
}

export async function removeMember(slug: string, email: string, actor: string) {
  const address = email.trim().toLowerCase();
  const result = await members().deleteOne({ _id: `${slug}|${address}` });
  if (result.deletedCount === 0) throw new HttpError(404, 'No such member');
  await logOrg(slug, actor, `Removed ${address}`);
  await queueEvent('superadmin.member.removed', slug, actor, { org: slug, email: address });
  return { removed: address };
}

/** The organizations a signed-in person can open, with the portals and their addresses (the launcher). */
export async function myOrgs(email: string) {
  const address = email.trim().toLowerCase();
  const apps = catalog().apps;
  const all = apps.map((a) => a.id);
  const admin = isPlatformAdmin(address);
  const list = await orgs().find(admin ? {} : { status: 'active' }, { projection: { 'logo.data': 0 } }).sort({ name: 1 }).toArray();
  const mine = admin ? [] : await members().find({ email: address }).toArray();
  return {
    admin,
    /** The partner page, for someone an organization approved as its partner. */
    partnerUrl: (await isPartner(address)) ? partnerPage() : null,
    orgs: list.flatMap((o) => {
      const m = mine.find((x) => x.org === o._id);
      if (!admin && !m) return [];
      const theirs = admin || m?.role !== 'member' ? all : all.filter((id) => m?.portals.includes(id));
      const ids = admin ? theirs : openedBy(o.subscription, theirs);
      const plan = o.subscription;
      return [{
        ...orgView(o), role: admin ? 'owner' : m?.role,
        plan: plan ? { name: plan.name, status: plan.status, endsAt: plan.endsAt?.getTime() ?? null, ended: ended(plan) } : null,
        portals: ids.map((id) => ({ id, name: apps.find((a) => a.id === id)?.name ?? id, url: `${appUrl(id)}/o/${o._id}` })),
      }];
    }),
  };
}

/** Re-sends every organization and member (a portal started and asked for a snapshot). */
export async function queueSnapshot(): Promise<void> {
  for await (const o of orgs().find()) await queueEvent('superadmin.org.upserted', o._id, 'snapshot', orgEvent(o));
  for await (const m of members().find()) await queueEvent('superadmin.member.upserted', m.org, 'snapshot', memberEvent(m));
}

onSnapshotRequest(queueSnapshot);
