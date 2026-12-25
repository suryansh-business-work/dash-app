/** The server's checks of plans and who has them. The web form checks the same with Yup (src/forms/plan.ts; parity.test.ts there compares). */
import { z } from 'zod';
import { INTERVALS, minorUnits, PLAN_CURRENCIES } from './planRules.ts';

export const planSchema = z.object({
  name: z.string().trim().min(1, 'Enter a name').max(60, 'Use 60 characters or fewer'),
  description: z.string().trim().max(300, 'Use 300 characters or fewer'),
  interval: z.enum(INTERVALS, 'Choose month or year'),
  prices: z.array(z.object({ currency: z.enum(PLAN_CURRENCIES, 'Choose a currency'), amount: z.string().trim() })
    .refine(({ currency, amount }) => minorUnits(currency, amount) !== null, { path: ['amount'], message: 'Enter an amount such as 49.00' }))
    .max(PLAN_CURRENCIES.length)
    .refine((prices) => new Set(prices.map((price) => price.currency)).size === prices.length, 'Use each currency once'),
  trialDays: z.number('Enter a number').int('Use whole days').min(0, 'Use 0 or more').max(365, 'Use 365 days or fewer'),
  seats: z.number('Enter a number').int('Use a whole number').min(1, 'Use at least 1').max(100_000, 'Use 100000 or fewer').nullable(),
  portals: z.array(z.string()).max(50).nullable(),
  aiMonthlyUsd: z.number('Enter a number').min(0, 'Use 0 or more').max(1_000_000, 'Use 1000000 or less').nullable(),
  offered: z.boolean(),
  version: z.number().int().min(0),
});
export type PlanInput = z.infer<typeof planSchema>;

const day = z.string().refine((value) => value === '' || (/^\d{4}-\d{2}-\d{2}$/.test(value) && !Number.isNaN(Date.parse(value))), 'Enter a date');

/** Giving an organization a plan by hand, or taking it off with an empty `plan`. */
export const assignSchema = z.object({
  plan: z.union([z.literal(''), z.string().regex(/^[0-9a-f]{24}$/, 'Choose a plan')]),
  trial: z.boolean(),
  /** The last day of it. Empty: a trial takes the plan's days, and another one goes on. */
  lastDay: day,
  version: z.number().int().min(1),
});
export type AssignInput = z.infer<typeof assignSchema>;
