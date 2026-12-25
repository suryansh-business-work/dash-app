/** Yup checks of plans: the same rules and words as server/platform/planSchemas.ts. */
import { array, boolean, mixed, number, object, string } from 'yup';
import { INTERVALS, minorUnits, PLAN_CURRENCIES, type Interval, type PlanCurrency } from '../../server/platform/planRules.ts';
import { text } from './check.ts';

/** An empty number field is no limit. */
export const orNull = (value: unknown): number | null => (value === '' || value === null ? null : Number(value));
const limit = () => number().typeError('Enter a number').defined().nullable();

export const planForm = object({
  name: text(60).min(1, 'Enter a name'),
  description: text(300),
  interval: mixed<Interval>().oneOf(INTERVALS, 'Choose month or year').defined(),
  prices: array(object({
    currency: mixed<PlanCurrency>().oneOf(PLAN_CURRENCIES, 'Choose a currency').defined(),
    amount: string().defined().trim().when('currency', ([currency], schema) => schema.test('price', 'Enter an amount such as 49.00', (value) => minorUnits(currency as string, value) !== null)),
  })).defined().test('once', 'Use each currency once', (prices) => new Set(prices.map((price) => price.currency)).size === prices.length),
  trialDays: number().typeError('Enter a number').defined().integer('Use whole days').min(0, 'Use 0 or more').max(365, 'Use 365 days or fewer'),
  seats: limit().integer('Use a whole number').min(1, 'Use at least 1').max(100_000, 'Use 100000 or fewer'),
  portals: array(string().defined()).defined().nullable(),
  aiMonthlyUsd: limit().min(0, 'Use 0 or more').max(1_000_000, 'Use 1000000 or less'),
  offered: boolean().defined(),
  version: number().defined(),
});

export const assignForm = object({
  plan: string().defined().matches(/^([0-9a-f]{24})?$/, 'Choose a plan'),
  trial: boolean().defined(),
  lastDay: string().defined().test('day', 'Enter a date', (value) => value === '' || (/^\d{4}-\d{2}-\d{2}$/.test(value) && !Number.isNaN(Date.parse(value)))),
  version: number().defined(),
});
