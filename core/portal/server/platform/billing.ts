/**
 * Paying for a plan online. An owner or admin chooses a plan and pays on the page of Stripe or Razorpay; what happened
 * comes back only as a signed webhook. Each one is written in a ledger (`platformPayEvents`) under its own id, so the
 * same one twice counts once. A webhook is a reason to look, not the answer: the subscription is read from the service
 * each time, so news that comes late, twice or in another order ends in the same state.
 *
 * Off until the keys of a service are set. No card data is seen, kept or logged here.
 */
import { randomUUID } from 'node:crypto';
import type { IncomingHttpHeaders } from 'node:http';
import { MongoServerError } from 'mongodb';
import { z } from 'zod';
import { noticeSoon } from '../account/deliver.ts';
import { getDb } from '../db.ts';
import { requestLimit } from '../rateLimit.ts';
import { HttpError, parseInput } from '../validate.ts';
import { signInUrl } from './access.ts';
import { manageable } from './loginPages.ts';
import { ended, payingOnline, PLAN_CURRENCIES, type Interval, type Online, type Plan, type Price, type Subscription } from './planRules.ts';
import { changeSubscription, findPlan, getOrgPlan, startOf, type OrgPlanView } from './plans.ts';
import { PROVIDERS, type News, type Provider, type ProviderId, type State } from './pay/provider.ts';
import { razorpay } from './pay/razorpay.ts';
import { stripe } from './pay/stripe.ts';
import { members, orgs } from './tenants.ts';

const DAY_MS = 24 * 60 * 60_000;
/** How long an organization stays open while a payment is late. */
const GRACE_DAYS = 14;
const BY = 'Online payment';

const services: Record<ProviderId, Provider | null> = { stripe: stripe(process.env), razorpay: razorpay(process.env) };
const ready = (): Provider[] => PROVIDERS.flatMap((id) => services[id] ?? []);
function serviceOf(id: ProviderId): Provider {
  const service = services[id];
  if (!service) throw new HttpError(409, 'Paying with this service is not set up here');
  return service;
}

/** Somebody went to pay. `plan` as it was then, for when it was deleted meanwhile. */
type CheckoutDoc = {
  _id: string; org: string; provider: ProviderId; plan: Plan; price: Price; interval: Interval; by: string; createdAt: Date;
  /** The organization was deleted: another one may have its address now. */
  gone?: boolean;
};
type PayEventDoc = { _id: string; provider: ProviderId; type: string; at: Date; receivedAt: Date; subscription: string | null; org: string | null; outcome: 'waiting' | 'done' | 'ignored' };
type PaymentDoc = { _id: string; org: string; provider: ProviderId; amount: number; currency: string; paid: boolean; at: Date; url: string | null; gone?: boolean };
const checkouts = () => getDb().collection<CheckoutDoc>('platformCheckouts');
const events = () => getDb().collection<PayEventDoc>('platformPayEvents');
const payments = () => getDb().collection<PaymentDoc>('platformPayments');

export type PaymentLine = { id: string; amount: number; currency: string; paid: boolean; at: number; url: string | null };
export type BillingView = OrgPlanView & { services: Array<{ id: ProviderId; name: string }>; payments: PaymentLine[] };

export async function getBilling(org: string, email: string): Promise<BillingView> {
  const view = await getOrgPlan(org, email);
  const lines = await payments().find({ org, gone: { $exists: false } }).sort({ at: -1, _id: -1 }).limit(50).toArray();
  return {
    ...view, services: ready().map(({ id, name }) => ({ id, name })),
    payments: lines.map(({ _id, amount, currency, paid, at, url }) => ({ id: _id, amount, currency, paid, at: at.getTime(), url })),
  };
}

const chooseSchema = z.object({ plan: z.string().max(40), currency: z.enum(PLAN_CURRENCIES, 'Choose a currency'), provider: z.enum(PROVIDERS, 'Choose how to pay') });
const askLimit = requestLimit(20, 60 * 60_000, 'Too many tries. Try again in an hour.');
/** The billing page of an organization, on this server. */
const pageFor = (org: string): string => signInUrl().replace(/\/signin$/, `/my-organizations/${org}/plan`);

/** `POST …/plan/checkout`: an owner or admin chose a plan. Answers the page to pay at; nothing changes until it is paid. */
export async function startCheckout(org: string, body: unknown, email: string): Promise<{ url: string }> {
  const doc = await manageable(org, email);
  const input = parseInput(chooseSchema, body);
  askLimit(org);
  const service = serviceOf(input.provider);
  const plan = await findPlan(input.plan);
  const price = plan.prices.find(({ currency }) => currency === input.currency);
  if (!plan.offered) throw new HttpError(404, 'plan: This plan does not exist');
  if (!price || price.amount === 0) throw new HttpError(409, 'plan: This plan cannot be paid online in this currency');
  const people = await members().countDocuments({ org });
  if (plan.seats !== null && people > plan.seats) throw new HttpError(409, `plan: ${plan.name} is for ${plan.seats} people and you have ${people}. Remove some first or choose a bigger plan.`);
  const now = doc.subscription;
  if (now?.plan === plan.id && payingOnline(now)) throw new HttpError(409, 'plan: You already pay for this plan');
  const ref = randomUUID();
  await checkouts().insertOne({ _id: ref, org, provider: service.id, plan, price, interval: plan.interval, by: email, createdAt: new Date() });
  return service.checkout({ ref, org, orgName: doc.name, email, plan, price, interval: plan.interval, back: pageFor(org) });
}

async function onlineOf(org: string, email: string): Promise<Online> {
  const { subscription } = await manageable(org, email);
  if (!subscription?.online || !payingOnline(subscription)) throw new HttpError(409, 'This organization has no plan that is paid online');
  return subscription.online;
}

/** `POST …/plan/manage`: the service's own page to change the card. */
export async function managePayment(org: string, email: string): Promise<{ url: string }> {
  const online = await onlineOf(org, email);
  askLimit(org);
  return { url: await serviceOf(online.provider).manage(online.id, pageFor(org)) };
}

/** `POST …/plan/cancel`: it stays open to the end of what is paid, and is not paid again. */
export async function cancelPayment(org: string, email: string): Promise<BillingView> {
  const online = await onlineOf(org, email);
  askLimit(org);
  const service = serviceOf(online.provider);
  await service.cancel(online.id, false);
  const state = await service.state(online.id);
  // Not every service says so in what it answers; that it was asked is known here.
  await settle(service, online.id, { ...state, cancelling: true }, email);
  return getBilling(org, email);
}

/** The organization's plan with what the service says now, or null when that changes nothing. */
export function subscriptionFrom(now: Subscription | null, plan: Plan, online: Online, state: State, today = Date.now()): { set: Subscription; what: string } | null {
  if (state.status === 'pending') return null;
  const same = now?.online?.id === online.id && now.online.provider === online.provider ? now : null;
  // Cancelling is not taken back by an answer that does not mention it.
  const cancelling = state.cancelling || same?.online?.cancelling === true;
  const until = state.paidUntil;
  const base = same ?? startOf(plan, 'active', null, new Date(today));
  const next: Subscription = { ...base, online: { ...online, cancelling }, status: 'active', endsAt: cancelling ? until : null };
  if (state.status === 'pastDue') {
    next.status = 'pastDue';
    // The days count from the first news of it, not from each failed try.
    next.endsAt = same?.status === 'pastDue' ? same.endsAt : new Date(today + GRACE_DAYS * DAY_MS);
  }
  if (state.status === 'cancelled') {
    next.status = 'cancelled';
    next.endsAt = same && ended(same, today) ? same.endsAt : new Date(today);
  } else if (cancelling && state.status === 'active') next.status = 'cancelled';
  if (same && same.status === next.status && same.endsAt?.getTime() === next.endsAt?.getTime() && same.online?.cancelling === cancelling) return null;
  const day = next.endsAt?.toISOString().slice(0, 10);
  const words = {
    active: same ? `The payment for the ${next.name} plan is in order again` : `Pays online for the ${next.name} plan`,
    pastDue: `A payment for the ${next.name} plan is late; open until ${day}`,
    cancelled: state.status === 'cancelled' ? `The online payment for the ${next.name} plan ended` : `Cancelled the online payment for the ${next.name} plan; open until ${day}`,
    trial: '',
  };
  return { set: next, what: words[next.status] };
}

/** Brings an organization to what the service says about one subscription. Answers the organization, or null when it is not ours. */
async function settle(service: Provider, id: string, state: State, actor: string): Promise<string | null> {
  const checkout = state.ref ? await checkouts().findOne({ _id: state.ref, provider: service.id }) : null;
  if (!checkout) return null;
  const doc = checkout.gone ? null : await orgs().findOne({ _id: checkout.org }, { projection: { subscription: 1 } });
  const { price, interval } = checkout;
  const online: Online = { provider: service.id, id, currency: price.currency, amount: price.amount, interval, chosenAt: checkout.createdAt, cancelling: false };
  const now = doc?.subscription?.online;
  const alive = state.status === 'active' || state.status === 'pastDue';
  if (!doc) {
    // The organization was deleted while somebody paid: it must not be charged again.
    if (alive) await service.cancel(id, true);
    return checkout.org;
  }
  if (now && now.id !== id) {
    if (now.chosenAt >= checkout.createdAt) {
      // An older choice that somebody still paid for, or news of the one that was replaced.
      if (alive) await service.cancel(id, true);
      return checkout.org;
    }
    // The newer choice takes the place of the older one, which must not be charged as well.
    if (state.status === 'active' && doc.subscription && doc.subscription.status !== 'cancelled') await endOther(now);
  }
  // A subscription that ended before it ever counted here changes nothing.
  if (state.status !== 'active' && now?.id !== id) return checkout.org;
  const plan = await findPlan(checkout.plan.id).catch(() => checkout.plan);
  let late = false;
  await changeSubscription(checkout.org, actor, (before) => {
    if (before?.online && before.online.id !== id && before.online.chosenAt >= online.chosenAt) return null;
    const next = subscriptionFrom(before, plan, online, state);
    late = next?.set.status === 'pastDue' && before?.status !== 'pastDue';
    return next;
  });
  if (late) await tellLate(checkout.org, plan.name);
  return checkout.org;
}

async function endOther(online: Online): Promise<void> {
  const service = serviceOf(online.provider);
  if ((await service.state(online.id)).status !== 'cancelled') await service.cancel(online.id, true);
}

async function tellLate(org: string, plan: string): Promise<void> {
  const [doc, owners] = await Promise.all([orgs().findOne({ _id: org }, { projection: { name: 1 } }), members().find({ org, role: 'owner' }).limit(20).toArray()]);
  for (const { email } of owners) {
    noticeSoon(email, {
      name: 'there', subject: `A payment for ${doc?.name ?? org} did not go through`,
      lines: [`The last payment for the ${plan} plan of ${doc?.name ?? org} did not go through. The card may have expired.`, `Everything stays open for ${GRACE_DAYS} days. Change the card on the plan page before that.`],
      button: { label: 'Open the plan', url: pageFor(org) },
    });
  }
}

/**
 * `POST /api/pay/<service>`: a webhook, with its body as it came. An answer that is not 200 makes the service send it
 * again, so it is 200 only once the news was worked through, or is none of ours.
 */
export async function hearPayment(id: string, body: Buffer, headers: IncomingHttpHeaders): Promise<{ received: true }> {
  const service = PROVIDERS.includes(id as ProviderId) ? services[id as ProviderId] : null;
  if (!service) throw new HttpError(404, 'Not found');
  const news = service.read(body, headers);
  const _id = `${service.id}:${news.id}`;
  try {
    await events().insertOne({ _id, provider: service.id, type: news.type.slice(0, 80), at: news.at, receivedAt: new Date(), subscription: news.subscription, org: null, outcome: 'waiting' });
  } catch (error) {
    if (!(error instanceof MongoServerError && error.code === 11000)) throw error;
    if ((await events().findOne({ _id }))?.outcome !== 'waiting') return { received: true };
  }
  const org = await work(service, news);
  await events().updateOne({ _id }, { $set: { org, outcome: org ? 'done' : 'ignored' } });
  return { received: true };
}

async function work(service: Provider, { subscription, payment }: News): Promise<string | null> {
  if (!subscription) return null;
  const org = await settle(service, subscription, await service.state(subscription), BY);
  if (org && payment) {
    const { id, ...rest } = payment;
    // A payment that failed and then went through is one line. A late piece of old news does not take that back.
    const _id = `${service.id}:${id}`;
    if (payment.paid) await payments().updateOne({ _id }, { $set: { ...rest, org, provider: service.id } }, { upsert: true });
    else await payments().updateOne({ _id }, { $setOnInsert: { ...rest, org, provider: service.id } }, { upsert: true });
  }
  return org;
}
