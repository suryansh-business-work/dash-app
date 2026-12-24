/**
 * Plans: what an organization pays and what it may use. Super-admins make them and give them to organizations; the
 * limits are held here (people), by every portal (which open, until when) and by the AI portal (spending of a month).
 * An organization without a plan has no limits.
 */
import { ObjectId } from 'mongodb';
import { getDb } from '../db.ts';
import { HttpError, parseInput } from '../validate.ts';
import { portalIds } from './catalog.ts';
import { manageable } from './loginPages.ts';
import { minorUnits, payingOnline, withAlways, type Interval, type Limits, type Online, type Plan, type Subscription } from './planRules.ts';
import { assignSchema, planSchema } from './planSchemas.ts';
import { bump, members, orgs, type OrgDoc } from './tenants.ts';

type PlanDoc = Omit<Plan, 'id'> & { _id: ObjectId; createdAt: Date; updatedAt: Date; updatedBy: string };
const plans = () => getDb().collection<PlanDoc>('platformPlans');
const DAY_MS = 24 * 60 * 60 * 1000;

function planView({ _id, createdAt: _created, updatedAt: _updated, updatedBy: _by, ...plan }: PlanDoc): Plan {
  return { id: _id.toHexString(), ...plan };
}

export const limitsOf = ({ seats, portals, aiMonthlyUsd }: Limits): Limits => ({ seats, portals, aiMonthlyUsd });

export async function findPlan(id: string): Promise<Plan> {
  const doc = ObjectId.isValid(id) ? await plans().findOne({ _id: new ObjectId(id) }) : null;
  if (!doc) throw new HttpError(404, 'plan: This plan does not exist');
  return planView(doc);
}

export const offeredPlans = async (): Promise<Plan[]> => (await plans().find({ offered: true }).sort({ 'prices.amount': 1, name: 1 }).toArray()).map(planView);

/** Every plan, with how many organizations have it. */
export async function listPlans(): Promise<Array<Plan & { organizations: number }>> {
  const [all, counts] = await Promise.all([
    plans().find().sort({ offered: -1, name: 1 }).toArray(),
    orgs().aggregate<{ _id: string; n: number }>([{ $match: { subscription: { $ne: null } } }, { $group: { _id: '$subscription.plan', n: { $sum: 1 } } }]).toArray(),
  ]);
  const count = new Map(counts.map((c) => [c._id, c.n]));
  return all.map((doc) => ({ ...planView(doc), organizations: count.get(doc._id.toHexString()) ?? 0 }));
}

function readPlan(body: unknown) {
  const { version, prices, portals, ...input } = parseInput(planSchema, body);
  const unknown = portals?.filter((id) => !portalIds().includes(id)) ?? [];
  if (unknown.length) throw new HttpError(400, `portals: Unknown portal ${unknown.join(', ')}`);
  return {
    version,
    set: { ...input, prices: prices.map(({ currency, amount }) => ({ currency, amount: minorUnits(currency, amount) ?? 0 })), portals: portals && withAlways(portals) },
  };
}

export async function createPlan(body: unknown, actor: string): Promise<Plan> {
  const now = new Date();
  const doc: PlanDoc = { _id: new ObjectId(), ...readPlan(body).set, version: 1, createdAt: now, updatedAt: now, updatedBy: actor };
  await plans().insertOne(doc);
  return planView(doc);
}

/** Changes a plan. The organizations that have it get its new limits and their portals are told. */
export async function updatePlan(id: string, body: unknown, actor: string): Promise<Plan> {
  await findPlan(id);
  const { version, set } = readPlan(body);
  const doc = await plans().findOneAndUpdate({ _id: new ObjectId(id), version }, { $set: { ...set, updatedAt: new Date(), updatedBy: actor }, $inc: { version: 1 } }, { returnDocument: 'after' });
  if (!doc) throw new HttpError(409, 'Someone else changed this plan. Reload and try again.');
  await bringUpToDate(planView(doc), actor);
  return planView(doc);
}

const sameLimits = (a: Subscription, plan: Plan): boolean => a.name === plan.name && JSON.stringify(limitsOf(a.limits)) === JSON.stringify(limitsOf(plan));

async function bringUpToDate(plan: Plan, actor: string): Promise<void> {
  const having = await orgs().find({ 'subscription.plan': plan.id }, { projection: { _id: 1 } }).toArray();
  for (const { _id } of having) {
    await changeSubscription(_id, actor, (now) => (now?.plan !== plan.id || sameLimits(now, plan) ? null
      : { set: { ...now, name: plan.name, limits: limitsOf(plan) }, what: `The ${plan.name} plan changed what it allows` }));
  }
}

export async function deletePlan(id: string): Promise<{ deleted: string }> {
  await findPlan(id);
  if (await orgs().countDocuments({ 'subscription.plan': id }, { limit: 1 })) throw new HttpError(409, 'Organizations have this plan. Give them another one first, or stop offering it.');
  await plans().deleteOne({ _id: new ObjectId(id) });
  return { deleted: id };
}

/** What `change` makes of the plan the organization has now, saved and told to the portals. `null` from it: nothing changes. */
export async function changeSubscription(org: string, actor: string, change: (now: Subscription | null) => { set: Subscription | null; what: string } | null): Promise<void> {
  for (let tries = 0; ; tries++) {
    const doc = await orgs().findOne({ _id: org }, { projection: { version: 1, subscription: 1 } });
    const next = doc && change(doc.subscription ?? null);
    if (!next) return;
    try {
      await bump(org, doc.version, { subscription: next.set }, actor, () => [next.what]);
      return;
    } catch (error) {
      // Someone saved the organization in between: read it again. Any other problem is one.
      if (!(error instanceof HttpError && error.status === 409) || tries >= 5) throw error;
    }
  }
}

export type SubscriptionView = Limits & { plan: string; name: string; status: Subscription['status']; endsAt: number | null; startedAt: number; online: { provider: Online['provider']; currency: string; amount: number; interval: Interval; cancelling: boolean } | null };
export type OrgPlanView = {
  org: { slug: string; name: string }; version: number;
  subscription: SubscriptionView | null;
  /** How many people it has. */
  people: number;
  /** The plans it can choose from; for super-admins every plan is on their own page. */
  plans: Plan[];
};

const onlineView = ({ online }: Subscription) => (online ? { provider: online.provider, currency: online.currency, amount: online.amount, interval: online.interval, cancelling: online.cancelling } : null);

export const subscriptionView = (s: Subscription | null | undefined): SubscriptionView | null =>
  (s ? { ...s.limits, plan: s.plan, name: s.name, status: s.status, endsAt: s.endsAt?.getTime() ?? null, startedAt: s.startedAt.getTime(), online: onlineView(s) } : null);

export async function getOrgPlan(org: string, email: string): Promise<OrgPlanView> {
  const doc = await manageable(org, email);
  const [people, offered] = await Promise.all([members().countDocuments({ org }), offeredPlans()]);
  return { org: { slug: org, name: doc.name }, version: doc.version, subscription: subscriptionView(doc.subscription), people, plans: offered };
}

export function startOf(plan: Plan, status: Subscription['status'], endsAt: Date | null, now = new Date()): Subscription {
  return { plan: plan.id, name: plan.name, limits: limitsOf(plan), status, endsAt, startedAt: now };
}

export const trialEnd = (plan: Plan, now = new Date()): Date => new Date(now.getTime() + plan.trialDays * DAY_MS);

/** A super-admin gives an organization a plan, or takes it off. */
export async function assignPlan(org: string, body: unknown, actor: string): Promise<OrgPlanView> {
  const doc: Pick<OrgDoc, '_id' | 'subscription'> = await manageable(org, actor);
  const input = parseInput(assignSchema, body);
  if (payingOnline(doc.subscription)) throw new HttpError(409, 'This organization pays its plan online. Cancel that first, so it is not charged for a plan it no longer has.');
  if (input.plan === '') {
    await bump(doc._id, input.version, { subscription: null }, actor, (before) => (before.subscription ? [`Took off the ${before.subscription.name} plan: no limits`] : []));
    return getOrgPlan(org, actor);
  }
  const plan = await findPlan(input.plan);
  if (input.trial && !input.lastDay && plan.trialDays === 0) throw new HttpError(400, 'lastDay: This plan has no trial days. Enter the last day.');
  const lastDay = input.lastDay ? new Date(Date.parse(input.lastDay) + DAY_MS) : null;
  if (lastDay && lastDay.getTime() <= Date.now()) throw new HttpError(400, 'lastDay: Choose today or a later day');
  const endsAt = lastDay ?? (input.trial ? trialEnd(plan) : null);
  const words = `${plan.name} plan${input.trial ? ', as a trial' : ''}${endsAt ? `, until ${endsAt.toISOString().slice(0, 10)}` : ''}`;
  await bump(doc._id, input.version, { subscription: startOf(plan, input.trial ? 'trial' : 'active', endsAt) }, actor, () => [`Given the ${words}`]);
  return getOrgPlan(org, actor);
}
