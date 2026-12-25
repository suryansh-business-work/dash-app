/** The payroll rules of the organization: pay types, deductions by rule, income tax. The shapes, their checks and the calls. */
import { rules, y, type FormOption } from '@dashapp/platform-ui';
import { hrDelete, hrPost, hrPut } from '../api.ts';

export type Basis = 'month' | 'fixed' | 'day' | 'hour';
export type PayType = { id: string; name: string; basis: Basis; active: boolean; uses: number };
export type Band = { upTo: number | null; employee: number; employer: number };
export type Scheme = {
  id: string; name: string; how: string; base: string; lines: string[]; employee: number; employer: number; bands: Band[]; ceiling: number | null; limit: number | null;
  countries: string[]; employmentTypes: string[]; from: string; until: string; beforeTax: boolean; rounding: string; active: boolean;
};
export type Slab = { upTo: number | null; percent: number };
export type TaxTable = {
  id: string; name: string; year: number; slabs: Slab[]; standardDeduction: number; rebateLimit: number; rebateMax: number; cess: number; active: boolean;
};
export type TaxRule = { mode: string; label: string; percent: number; regime: string; startMonth: number; rounding: string };
export type Mark = { mark: string; label: string; part: number };
export type PayRules = {
  version: number; payTypes: PayType[]; marks: Mark[]; deductions: Scheme[]; tax: TaxRule; taxTables: TaxTable[]; log: Array<{ at: string; by: string; what: string }>;
  /** The year of the figures that an organization in India can start from, while it has no rules of its own. */
  starter: number | null;
  currency: string; taxYear: number; month: string; employmentTypes: FormOption[]; countries: FormOption[];
};
export type Tried = {
  deductions: Array<{ name: string; employee: number; employer: number; note: string }>; gross: number; taxable: number; tax: number; taxLabel: string; taxNote: string;
  noTable: boolean; taxYear: number; yearIncome: number | null; yearTax: number | null; net: number; employer: number;
};

export type Part = 'pay-types' | 'deductions' | 'tax-tables' | 'tax' | 'marks';

/** Saves an entry of a part; without an id it is a new one. */
export const saveRule = (org: string, part: Part, id: string | null, version: number, value: unknown) =>
  (id ? hrPut(org, `pay-rules/${part}/${encodeURIComponent(id)}`, { version, value }) : hrPost(org, `pay-rules/${part}`, { version, value }));
export const startRules = (org: string, version: number) => hrPost(org, 'pay-rules/starter', { version });
export const removeRule = (org: string, part: Part, id: string) => hrDelete(org, `pay-rules/${part}/${encodeURIComponent(id)}`);

export const BASIS: Record<Basis, string> = { month: 'A monthly salary', fixed: 'A fixed amount a month', day: 'A rate for each day', hour: 'A rate for each hour' };
export const BASIS_HINT = 'A monthly salary is less for unpaid leave and days not employed; a fixed amount stays the same. Rates are paid for the time worked.';
export const HOW: Record<string, string> = { percent: 'A percentage', amount: 'An amount a month', bands: 'An amount by wage band' };
export const BASE: Record<string, string> = { gross: 'The gross pay', basic: 'The basic', lines: 'Some earnings' };
export const ROUNDING: Record<string, string> = { cent: 'To two decimals', whole: 'To the nearest whole amount', 'whole-up': 'Up to the next whole amount' };
export const MODE: Record<string, string> = { none: 'Not withheld', flat: 'One percentage for everyone', slabs: 'By tax table' };

const MAX = 100_000_000;
const amount = () => rules.money().max(MAX, 'That amount is too large');
const share = () => amount().default(0);
const percent = () => y.number().min(0, 'Use 0 to 100 percent').max(100, 'Use 0 to 100 percent').default(0);
/** An amount that may be empty: no limit then. */
const maybe = () => amount().nullable().default(null);
const month = () => y.string().trim().matches(/^\d{4}-(0[1-9]|1[0-2])$/, { message: 'Use a YYYY-MM month', excludeEmptyString: true }).default('');
const name = (max = 60) => rules.text(max).required('Give it a name');

/** Steps of bands and slabs: each ends higher than the one before, and only the last may be open. */
export function stepProblem(steps: ReadonlyArray<{ upTo?: number | null }>): { at: number; message: string } | null {
  let before = 0;
  for (const [at, { upTo }] of steps.entries()) {
    if (upTo == null && at + 1 < steps.length) return { at, message: 'Only the last step can be without an end' };
    if (upTo != null && upTo <= before) return { at, message: 'Each step must end higher than the one before' };
    before = upTo ?? before;
  }
  return null;
}

/** The test of a list of steps, at the row that is wrong; `last` is what a last step with an end gets to read. */
const climbs = (key: string, last?: string) => <E>(ends: ReadonlyArray<{ upTo?: number | null }>, context: { createError: (at: { path: string; message: string }) => E }): E | true => {
  const wrong = stepProblem(ends) ?? (last && ends.at(-1)?.upTo != null ? { at: ends.length - 1, message: last } : null);
  return wrong ? context.createError({ path: `${key}.${wrong.at}.upTo`, message: wrong.message }) : true;
};

export const payTypeSchema = y.object({ name: name(), basis: y.string().required(), active: y.boolean().required() });

export const marksSchema = y.object({
  marks: y.array().of(y.object({
    mark: y.string().required(),
    part: y.number().typeError('Use 0 to 1 of a day').required('Use 0 to 1 of a day').min(0, 'Use 0 to 1 of a day').max(1, 'Use 0 to 1 of a day'),
  })).required(),
});

const band = y.object({ upTo: maybe(), employee: share(), employer: share() });

export const schemeSchema = y.object({
  name: name(),
  how: y.string().required(),
  base: y.string().required(),
  lines: y.array().of(y.string().required()).required().when('base', ([base], s) => (base === 'lines' ? s.min(1, 'Name at least one earning') : s)),
  employee: share(), employer: share(),
  bands: y.array().of(band).required().when('how', ([how], s) => (how === 'bands' ? s.min(1, 'Add at least one band').test('steps', climbs('bands')) : s.transform(() => []))),
  ceiling: maybe(), limit: maybe(),
  countries: y.array().of(y.string().required()).required(),
  employmentTypes: y.array().of(y.string().required()).required(),
  from: month(),
  until: month().test('after', 'The last month is before the first', function after(v) { return !v || v >= (this.parent.from as string); }),
  beforeTax: y.boolean().required(), rounding: y.string().required(), active: y.boolean().required(),
}).test('shares', (v, context) => {
  if (v.how === 'bands') return true;
  const most = v.how === 'percent' ? 100 : MAX;
  for (const key of ['employee', 'employer'] as const) if (v[key] > most) return context.createError({ path: key, message: 'Use 0 to 100 percent' });
  return v.employee + v.employer > 0 || context.createError({ path: 'employee', message: 'Give the employee or the employer a share' });
});

export const taxSchema = y.object({
  mode: y.string().required(),
  label: name(),
  percent: percent().when('mode', ([mode], s) => (mode === 'flat' ? s.moreThan(0, 'Use more than 0 percent') : s)),
  regime: y.string().default('').when('mode', ([mode], s) => (mode === 'slabs' ? s.required('Choose a tax table') : s)),
  startMonth: y.number().required(),
  rounding: y.string().required(),
});

export const tableSchema = y.object({
  name: name(),
  year: rules.whole(2000, 2100, 'Use a year from 2000 to 2100'),
  slabs: y.array().of(y.object({ upTo: maybe(), percent: percent() })).required().min(1, 'Add at least one slab').test('steps', climbs('slabs', 'Leave the last slab without an end')),
  standardDeduction: share(), rebateLimit: share(), rebateMax: share(), cess: percent(),
  active: y.boolean().required(),
});

export const trySchema = y.object({
  month: month().required('Choose a month'),
  gross: amount().required('Enter an amount above zero').moreThan(0, 'Enter an amount above zero'),
  basic: maybe().test('part', 'The basic is a part of the gross pay', function part(v) { return v == null || v <= (this.parent.gross as number); }),
  country: y.string().default(''),
  employmentType: y.string().default(''),
  regime: y.string().default(''),
  taxExempt: y.boolean().required(),
});

export const choiceSchema = y.object({
  taxExempt: y.boolean().required(),
  taxPercent: percent().nullable().default(null),
  regime: y.string().default(''),
  skip: y.array().of(y.string().required()).required(),
  note: rules.text(500),
});

/** A number as a form field holds it. */
export const typed = (n: number | null | undefined): string => (n == null ? '' : String(n));

/** Whom a deduction takes how much from, in a few words. */
export function shareText(d: Scheme, money: (n: number) => string): string {
  if (d.how === 'bands') return `${d.bands.length} ${d.bands.length === 1 ? 'band' : 'bands'}`;
  const of = (n: number) => (d.how === 'percent' ? `${n}%` : money(n));
  return [d.employee > 0 && `Employee ${of(d.employee)}`, d.employer > 0 && `employer ${of(d.employer)}`].filter(Boolean).join(', ');
}
