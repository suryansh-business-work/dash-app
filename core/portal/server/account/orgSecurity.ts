/**
 * What an organization asks of the accounts of its people: two-step sign-in, and a minimum age to create an account.
 * Set by its owners and admins (and super-admins). Everything is off until someone turns it on. They also see who has
 * two-step sign-in, and can reset it for someone who lost their phone, with a reason that is kept and told.
 */
import type { IncomingMessage } from 'node:http';
import type { ObjectId } from 'mongodb';
import { requireUserDoc, users, type UserDoc } from '../auth.ts';
import { getDb } from '../db.ts';
import { manageable } from '../platform/loginPages.ts';
import { partnerOrgs } from '../platform/partners.ts';
import { isPlatformAdmin, members, orgs } from '../platform/tenants.ts';
import { HttpError, parseInput } from '../validate.ts';
import { noticeSoon } from './deliver.ts';
import { orgSecuritySchema, resetSchema, type Rule } from './schemas.ts';
import { endSessions } from './sessions.ts';
import { confirmItIsThem, isOn, twoFactorOf, twoFactors } from './twoFactor.ts';

export type OrgSecurityDoc = { _id: string; twoFactor: Rule; minAge: number; version: number; updatedAt: Date; updatedBy: string };
/** What was done to somebody's second step by somebody else. `org` is null when a super-admin did it for another one. */
export type SecurityLogDoc = { org: string | null; userId: ObjectId; email: string; action: 'two-factor-reset'; by: string; reason: string; at: Date };

export const orgSecurity = () => getDb().collection<OrgSecurityDoc>('platformOrgSecurity');
export const securityLog = () => getDb().collection<SecurityLogDoc>('accountSecurityLog');

export type RuleFor = { rule: Rule; orgs: string[] };

/** The organizations whose rules count for this email: where it is a member, and where it is a partner now. */
async function orgsOf(email: string, among: string[]): Promise<string[]> {
  const [mine, partnerOf] = await Promise.all([members().find({ email, org: { $in: among } }, { projection: { org: 1 } }).toArray(), partnerOrgs(email)]);
  return [...mine.map((m) => m.org), ...partnerOf.map((p) => p.org).filter((org) => among.includes(org))];
}

/** The strictest rule of the active organizations this person belongs to or is a partner of, and which of them ask for it. */
export async function rulesFor(email: string): Promise<RuleFor> {
  const strict = await orgSecurity().find({ twoFactor: { $ne: 'off' } }).toArray();
  if (strict.length === 0) return { rule: 'off', orgs: [] };
  const mine = await orgsOf(email, strict.map((s) => s._id));
  const active = await orgs().find({ _id: { $in: mine }, status: 'active' }, { projection: { name: 1 } }).sort({ name: 1 }).toArray();
  if (active.length === 0) return { rule: 'off', orgs: [] };
  const ruleOf = (id: string) => strict.find((s) => s._id === id)?.twoFactor;
  const rule = active.some((o) => ruleOf(o._id) === 'app') ? 'app' : 'any';
  return { rule, orgs: active.filter((o) => ruleOf(o._id) === rule).map((o) => o.name) };
}

/** What still keeps this person out of the portals, or null: a second step that an organization asks for. */
export async function setupNeeded(user: UserDoc): Promise<RuleFor | null> {
  const asked = await rulesFor(user.email);
  if (asked.rule === 'off') return null;
  const doc = await twoFactorOf(user._id);
  return (asked.rule === 'app' ? doc?.app : isOn(doc)) ? null : asked;
}

/** The age an invitation asks for: the highest of the organizations that invited this email or approved it as a partner. */
export async function minAgeFor(email: string): Promise<number> {
  const asking = await orgSecurity().find({ minAge: { $gt: 0 } }).sort({ minAge: -1 }).toArray();
  if (asking.length === 0) return 0;
  const mine = await orgsOf(email, asking.map((a) => a._id));
  return asking.find((a) => mine.includes(a._id))?.minAge ?? 0;
}

export type OrgSecurityView = {
  org: { slug: string; name: string };
  twoFactor: Rule; minAge: number; version: number; updatedAt: number | null; updatedBy: string | null;
  people: Array<{ email: string; name: string; role: string; account: boolean; app: boolean; message: boolean }>;
  log: Array<{ email: string; by: string; reason: string; at: number }>;
};

export async function getOrgSecurity(org: string, email: string): Promise<OrgSecurityView> {
  const owner = await manageable(org, email);
  const [doc, team, log] = await Promise.all([
    orgSecurity().findOne({ _id: org }), members().find({ org }).sort({ email: 1 }).toArray(),
    securityLog().find({ org }).sort({ at: -1 }).limit(50).toArray(),
  ]);
  const accounts = await users().find({ email: { $in: team.map((m) => m.email) } }, { projection: { email: 1, name: 1 } }).toArray();
  const steps = await twoFactors().find({ _id: { $in: accounts.map((a) => a._id) } }, { projection: { 'app.since': 1, 'message.channel': 1 } }).toArray();
  return {
    org: { slug: org, name: owner.name }, twoFactor: doc?.twoFactor ?? 'off', minAge: doc?.minAge ?? 0, version: doc?.version ?? 0,
    updatedAt: doc?.updatedAt.getTime() ?? null, updatedBy: doc?.updatedBy ?? null,
    people: team.map((m) => {
      const account = accounts.find((a) => a.email === m.email);
      const step = account && steps.find((s) => s._id.equals(account._id));
      return { email: m.email, name: account?.name ?? '', role: m.role, account: Boolean(account), app: Boolean(step?.app), message: Boolean(step?.message) };
    }),
    log: log.map((l) => ({ email: l.email, by: l.by, reason: l.reason, at: l.at.getTime() })),
  };
}

export async function saveOrgSecurity(org: string, body: unknown, actor: UserDoc): Promise<OrgSecurityView> {
  await manageable(org, actor.email);
  const { version, ...input } = parseInput(orgSecuritySchema, body);
  const own = await members().findOne({ _id: `${org}|${actor.email}` });
  if (input.twoFactor !== 'off' && own) {
    const mine = await twoFactorOf(actor._id);
    if (!(input.twoFactor === 'app' ? mine?.app : isOn(mine))) {
      throw new HttpError(409, `twoFactor: Turn on ${input.twoFactor === 'app' ? 'an authenticator app' : 'two-step sign-in'} for yourself first, so this does not lock you out`);
    }
  }
  const set = { ...input, updatedAt: new Date(), updatedBy: actor.email };
  const stale = new HttpError(409, 'Someone else changed these settings. Reload and try again.');
  if (version === 0) {
    const { upsertedCount } = await orgSecurity().updateOne({ _id: org }, { $setOnInsert: { ...set, version: 1 } }, { upsert: true });
    if (upsertedCount === 0) throw stale;
  } else if ((await orgSecurity().updateOne({ _id: org, version }, { $set: set, $inc: { version: 1 } })).matchedCount === 0) throw stale;
  return getOrgSecurity(org, actor.email);
}

/** Takes the second step off an account: the phone is gone. Every session ends, the person is told, the reason is kept. */
async function reset(target: UserDoc, actor: UserDoc, org: string | null, reason: string): Promise<void> {
  const doc = await twoFactorOf(target._id);
  if (!isOn(doc)) throw new HttpError(409, 'email: This person does not use two-step sign-in');
  await securityLog().insertOne({ org, userId: target._id, email: target.email, action: 'two-factor-reset', by: actor.email, reason, at: new Date() });
  await twoFactors().deleteOne({ _id: target._id });
  await endSessions(target);
  noticeSoon(target.email, {
    name: target.name, subject: 'Your two-step sign-in was reset',
    lines: [`${actor.name} (${actor.email}) reset it and gave this reason: ${reason}`, 'You were signed out everywhere and can sign in with your password. Set it up again under Profile.', 'If you did not ask for this, change your password now.'],
  });
}

/**
 * An owner or admin resets somebody of their organization. Not themselves, not an owner when they are an admin, and
 * nobody whose account opens more than their own organization: that takes a super-admin.
 */
export async function resetInOrg(org: string, req: IncomingMessage, body: unknown): Promise<OrgSecurityView> {
  const actor = await requireUserDoc(req);
  await manageable(org, actor.email);
  const { email, reason, ...proof } = parseInput(resetSchema, body);
  if (email === actor.email) throw new HttpError(403, 'You cannot reset your own. Use a recovery code, or ask another owner or admin.');
  const platform = isPlatformAdmin(actor.email);
  const member = await members().findOne({ _id: `${org}|${email}` });
  if (!member) throw new HttpError(404, 'email: This person is not a member');
  const own = await members().findOne({ _id: `${org}|${actor.email}` });
  if (!platform && member.role === 'owner' && own?.role !== 'owner') throw new HttpError(403, 'Only an owner can do this for an owner');
  const elsewhere = async () => (await members().countDocuments({ email, org: { $ne: org } }, { limit: 1 })) > 0 || (await partnerOrgs(email)).some((p) => p.org !== org);
  if (!platform && (isPlatformAdmin(email) || (await elsewhere()))) {
    throw new HttpError(403, 'Only a super-admin of DashApp can do this for this person');
  }
  await confirmItIsThem(req, actor, proof);
  const target = await users().findOne({ email });
  if (!target) throw new HttpError(409, 'email: This person does not use two-step sign-in');
  await reset(target, actor, org, reason);
  return getOrgSecurity(org, actor.email);
}

/** A super-admin resets any account. Their own takes another super-admin. */
export async function resetAny(req: IncomingMessage, body: unknown): Promise<{ reset: string }> {
  const actor = await requireUserDoc(req);
  if (!isPlatformAdmin(actor.email)) throw new HttpError(403, 'Only platform administrators can do this');
  const { email, reason, ...proof } = parseInput(resetSchema, body);
  if (email === actor.email) throw new HttpError(403, 'You cannot reset your own. Use a recovery code, or ask another super-admin.');
  await confirmItIsThem(req, actor, proof);
  const target = await users().findOne({ email });
  if (!target) throw new HttpError(404, 'email: There is no account with this email');
  await reset(target, actor, null, reason);
  return { reset: email };
}
