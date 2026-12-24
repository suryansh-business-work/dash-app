/** What a plan can be and what it allows, without Zod or a database, so the web can use it too. */

/** Currencies a plan can be priced in: the ones Stripe and Razorpay both take in ordinary minor units. */
export const PLAN_CURRENCIES = ['USD', 'EUR', 'GBP', 'INR', 'AUD', 'CAD', 'SGD', 'AED', 'JPY'] as const;
export type PlanCurrency = (typeof PLAN_CURRENCIES)[number];
export const INTERVALS = ['month', 'year'] as const;
export type Interval = (typeof INTERVALS)[number];

/** An amount in the currency's smallest unit: 4900 is 49.00 USD, 4900 is ¥4,900. */
export type Price = { currency: PlanCurrency; amount: number };
export type Limits = {
  /** How many people it can have; null: no limit. */
  seats: number | null;
  /** The portals in it; null: all. The Admin portal is always one of them. */
  portals: string[] | null;
  /** AI spending for a calendar month in US dollars; null: no cap. */
  aiMonthlyUsd: number | null;
};
export type Plan = Limits & {
  id: string; name: string; description: string; interval: Interval; prices: Price[]; trialDays: number;
  /** Organizations can choose it themselves. One that is not offered stays with those who have it. */
  offered: boolean; version: number;
};

/** The subscription at Stripe or Razorpay that pays for a plan (billing.ts). */
export type Online = {
  provider: 'stripe' | 'razorpay'; id: string; currency: string; amount: number; interval: Interval;
  /** When somebody chose it: the newest choice counts. */
  chosenAt: Date;
  /** It is paid no more; it stays open to the end of what is paid. */
  cancelling: boolean;
};

export const SUBSCRIPTION_STATES = ['trial', 'active', 'pastDue', 'cancelled'] as const;
/** The plan of one organization, kept on the organization with a copy of the limits (plans.ts keeps them the same). */
export type Subscription = {
  plan: string; name: string; limits: Limits;
  status: (typeof SUBSCRIPTION_STATES)[number];
  /** From then on it opens nothing. Null: it goes on. */
  endsAt: Date | null;
  startedAt: Date;
  /** Set when it is paid online; without it a super-admin gave the plan. */
  online?: Online;
};

/** Will the service charge the organization again? */
export const payingOnline = (s: Subscription | null | undefined): boolean => Boolean(s?.online && !s.online.cancelling && s.status !== 'cancelled');

const ALWAYS = 'admin';
export const withAlways = (portals: string[]): string[] => [...new Set([ALWAYS, ...portals])].sort();

export const decimalsOf = (currency: string): number => new Intl.NumberFormat('en', { style: 'currency', currency }).resolvedOptions().maximumFractionDigits ?? 2;

/** What was typed as a price, in minor units, or null when it is no price in this currency. */
export function minorUnits(currency: string, typed: string): number | null {
  const decimals = decimalsOf(currency);
  const match = /^(\d{1,9})(?:\.(\d+))?$/.exec(typed.trim());
  if (!match || (match[2]?.length ?? 0) > decimals) return null;
  return Number(match[1]) * 10 ** decimals + Number((match[2] ?? '').padEnd(decimals, '0') || 0);
}

/** The same the other way, for the form: 4900 USD is "49.00". */
export const typedPrice = ({ currency, amount }: Price): string => (amount / 10 ** decimalsOf(currency)).toFixed(decimalsOf(currency));

export function priceText({ currency, amount }: Price, interval?: Interval, locale = 'en'): string {
  const money = new Intl.NumberFormat(locale, { style: 'currency', currency }).format(amount / 10 ** decimalsOf(currency));
  return interval ? `${money} a ${interval}` : money;
}

export const ended = (subscription: Pick<Subscription, 'endsAt'> | null | undefined, now = Date.now()): boolean =>
  subscription?.endsAt != null && subscription.endsAt.getTime() <= now;

/** The portals of `ids` that an organization with this plan opens now. Without a plan: all of them. */
export function openedBy(subscription: Subscription | null | undefined, ids: string[], now = Date.now()): string[] {
  if (!subscription) return ids;
  if (ended(subscription, now)) return [];
  const { portals } = subscription.limits;
  return portals === null ? ids : ids.filter((id) => portals.includes(id));
}
