/** Payroll inputs: a run's month and one-off adjustments. */
import { rules, y } from '@dashapp/platform-ui';
import { optional } from '../rules.ts';

export const PAYROLL_LIMITS = { labelMax: 60, noteMax: 500, amountMax: 100_000_000 } as const;
const P = PAYROLL_LIMITS;

export const prepareSchema = y.object({
  /** Which months are open the plan says. */
  month: y.string().required('Choose a month'),
  /** Who is left out of the run, of everyone who can be paid. */
  leaveOut: y.array().of(y.string().required()).required(),
});

const ABOVE = 'Enter an amount above zero';
export const adjustmentSchema = y.object({
  label: rules.text(P.labelMax).required('Name the adjustment'),
  kind: y.string().oneOf(['earning', 'deduction'] as const).required(),
  amount: rules.money().required(ABOVE).moreThan(0, ABOVE).max(P.amountMax, 'That amount is too large'),
  /** Only money paid out can be free of tax. */
  taxFree: y.boolean().when('kind', ([kind], s) => s.transform((v: boolean) => (kind === 'earning' && v) || undefined)),
  note: optional(P.noteMax),
});

/** The time worked that HR enters for a salary by rate; empty: what the attendance says. */
export const unitsSchema = y.object({
  units: y.number().typeError('Enter a number').nullable().default(null).min(0, 'Use 0 or more').max(1000, 'Use at most 1000')
    .test('decimals', 'Use at most 2 decimals', (v) => v == null || Math.round(v * 100) / 100 === v),
});
