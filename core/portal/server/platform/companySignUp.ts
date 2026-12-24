/**
 * A company signs itself up: a form, a code by email, and then an account that owns a new organization with a trial of
 * the chosen plan. This is a door for anybody, so it is closed until a super-admin opens it.
 *
 * The answer to the form is the same whether the address has an account or not. Somebody who has one gets an email that
 * says so, and no code works.
 */
import type { IncomingMessage, ServerResponse } from 'node:http';
import { ObjectId } from 'mongodb';
import { codeEmail, enter, insertAccount, type SignUpStep } from '../account/signUp.ts';
import { close, find, finish, open } from '../account/codes.ts';
import { channelsReady, masked, sendInstead } from '../account/deliver.ts';
import { checkSignUp } from '../account/policy.ts';
import { challengeSchema, confirmMessageSchema } from '../account/schemas.ts';
import { clientIp, users, type PublicUser, type UserDoc } from '../auth.ts';
import { getDb } from '../db.ts';
import { hashPassword } from '../password.ts';
import { requestLimit } from '../rateLimit.ts';
import { HttpError, parseInput } from '../validate.ts';
import { signInUrl } from './access.ts';
import { portalIds } from './catalog.ts';
import { companySchema, companySettingsSchema, type CompanySettings } from './companySchemas.ts';
import { linkFromName } from './loginPageSchemas.ts';
import { loginPages } from './loginPageStore.ts';
import type { Plan } from './planRules.ts';
import { findPlan, offeredPlans, startOf, trialEnd } from './plans.ts';
import { createOrg, deleteOrg, orgs, upsertMember } from './tenants.ts';

const settings = () => getDb().collection<CompanySettings & { _id: string; updatedAt: Date; updatedBy: string }>('platformSettings');
const KEY = 'companySignUp';
/** What one IP address can ask for: a code, and a new company. */
const askLimit = requestLimit(6, 60 * 60_000, 'Too many requests. Try again in an hour.');
const newLimit = requestLimit(3, 24 * 60 * 60_000, 'Too many new companies from here today. Try again tomorrow.');
const closed = () => new HttpError(403, 'New companies cannot sign up here at the moment');

/** The plans a company can start with by itself: what is offered with trial days. */
const startPlans = async (): Promise<Plan[]> => (await offeredPlans()).filter((plan) => plan.trialDays > 0);

export async function readCompanySettings(): Promise<CompanySettings> {
  const doc = await settings().findOne({ _id: KEY });
  return { open: doc?.open ?? false, version: doc?.version ?? 0 };
}

export async function saveCompanySettings(body: unknown, actor: string): Promise<CompanySettings> {
  const { open: wanted, version } = parseInput(companySettingsSchema, body);
  if (wanted) {
    if (!(await channelsReady()).email) throw new HttpError(409, 'open: This server cannot send email, and a new company has to get a code');
    if ((await startPlans()).length === 0) throw new HttpError(409, 'open: First offer a plan with trial days, under Plans');
  }
  const set = { open: wanted, updatedAt: new Date(), updatedBy: actor };
  const saved = version === 0
    ? (await settings().updateOne({ _id: KEY }, { $setOnInsert: { ...set, version: 1 } }, { upsert: true })).upsertedCount
    : (await settings().updateOne({ _id: KEY, version }, { $set: set, $inc: { version: 1 } })).matchedCount;
  if (saved === 0) throw new HttpError(409, 'Someone else changed this. Reload and try again.');
  return readCompanySettings();
}

export type CompanyRules = { open: boolean; plans: Plan[] };

/** What the page needs, before anyone is signed in. */
export async function companyRules(): Promise<CompanyRules> {
  if (!(await readCompanySettings()).open) return { open: false, plans: [] };
  const plans = await startPlans();
  return { open: plans.length > 0, plans };
}

async function startPlan(id: string): Promise<Plan> {
  if (!(await readCompanySettings()).open) throw closed();
  const plan = await findPlan(id);
  if (!plan.offered || plan.trialDays === 0) throw new HttpError(404, 'plan: This plan does not exist');
  return plan;
}

type Wanted = { company: string; plan: string };

async function sendTo(id: string, account: UserDoc): Promise<void> {
  if ((await users().countDocuments({ email: account.email }, { limit: 1 })) === 0) return codeEmail(id, account.email);
  await sendInstead(account.email, {
    name: 'there', subject: 'You already have a DashApp account',
    lines: ['Someone, perhaps you, filled in the form for a new company with this address. It already has an account, so nothing was made.', 'Sign in to open the organizations you belong to. If it was not you, you do not have to do anything.'],
    button: { label: 'Sign in', url: signInUrl() },
  });
}

/** `POST /api/auth/company`: the form. Nothing is made until the code from the email. */
export async function startCompany(req: IncomingMessage, body: unknown): Promise<SignUpStep> {
  if (!(await readCompanySettings()).open) throw closed();
  const input = parseInput(companySchema, body);
  askLimit(clientIp(req));
  await startPlan(input.plan);
  await checkSignUp(input.email, input.dob ?? '');
  const now = new Date();
  const account: UserDoc = {
    _id: new ObjectId(), name: input.name, email: input.email, passwordHash: await hashPassword(input.password), createdAt: now, updatedAt: now, dob: input.dob || null, photoUpdatedAt: null,
  };
  const wanted: Wanted = { company: input.company, plan: input.plan };
  const { token, id } = await open('company', account, { account, value: JSON.stringify(wanted) });
  try {
    await sendTo(id, account);
  } catch (error) {
    await close(id);
    throw error;
  }
  return { verify: { challenge: token, sentTo: masked(account.email) } };
}

async function waiting(token: string): Promise<{ id: string; account: UserDoc; wanted: Wanted }> {
  const { _id: id, account, value } = await find(token, 'company');
  if (!account) throw closed();
  return { id, account, wanted: JSON.parse(value) as Wanted };
}

/** `POST /api/auth/company/send`: another code, in place of the one before. */
export async function resendCompanyCode(req: IncomingMessage, body: unknown): Promise<{ sentTo: string }> {
  const { id, account, wanted } = await waiting(parseInput(challengeSchema, body).challenge);
  askLimit(clientIp(req));
  await startPlan(wanted.plan);
  await sendTo(id, account);
  return { sentTo: masked(account.email) };
}

/** An address for the organization that is no portal's, no other organization's and nobody's login page. */
async function freeSlug(name: string): Promise<string> {
  for (let attempt = 1; attempt <= 200; attempt++) {
    const slug = linkFromName(name, attempt);
    const used = portalIds().includes(slug) || (await orgs().countDocuments({ _id: slug }, { limit: 1 })) > 0 || (await loginPages().countDocuments({ slug }, { limit: 1 })) > 0;
    if (!used) return slug;
  }
  throw new HttpError(409, 'company: Choose another name');
}

/** `POST /api/auth/company/confirm`: the code is right: the account, its organization and the trial. */
export async function confirmCompany(req: IncomingMessage, res: ServerResponse, body: unknown): Promise<PublicUser> {
  const { challenge, code } = parseInput(confirmMessageSchema, body);
  const { account, wanted } = await waiting(challenge);
  await finish(challenge, 'company', account, { code });
  newLimit(clientIp(req));
  const plan = await startPlan(wanted.plan);
  await checkSignUp(account.email, account.dob ?? '');
  const now = new Date();
  const doc = { ...account, createdAt: now, updatedAt: now };
  await insertAccount(doc);
  let made: string | null = null;
  try {
    const org = await createOrg({ name: wanted.company, slug: await freeSlug(wanted.company) }, doc.email, startOf(plan, 'trial', trialEnd(plan, now), now));
    made = org.slug;
    await upsertMember(org.slug, { email: doc.email, role: 'owner', portals: [] }, doc.email);
  } catch (error) {
    // Half of it helps nobody: without an owner the organization, and without an organization the account, stay in the way.
    if (made) await deleteOrg(made, { confirmName: wanted.company }, doc.email);
    await users().deleteOne({ _id: doc._id });
    throw error;
  }
  return enter(req, res, doc);
}
