/** HR settings: employee codes, defaults for new hires, the working week, the leave year and the pay calendar. */
import { rules, y } from '@dashapp/platform-ui';
import { CALC, type Calc, type TemplateLine } from '../people/template.ts';

export const SETTINGS_LIMITS = { prefixMax: 6, templateMax: 20, templateLabelMax: 60, fixedMax: 100_000_000 } as const;
const S = SETTINGS_LIMITS;

const whole = (min: number, max: number, message = `Between ${min} and ${max}`) => rules.whole(min, max, message);

const templateRow = y.object({
  label: rules.text(S.templateLabelMax).required('Name this pay line'),
  kind: y.string().oneOf(['earning', 'deduction', 'employer'] as const).required(),
  calc: y.string().oneOf(Object.keys(CALC) as Calc[]).required(),
  amount: rules.money().max(S.fixedMax, `Enter an amount from 0 to ${S.fixedMax}`)
    .when('calc', ([calc], amount) => (String(calc).startsWith('percent') ? amount.max(100, 'A percentage is at most 100') : amount)),
  targetLinked: y.boolean().required(),
});

/** The template as a whole: it starts with the basic, and one earning at most takes the balance. */
function templateProblem(rows: ReadonlyArray<{ calc: string; kind: string }>): string | null {
  const balances = rows.filter((r) => r.calc === 'balance');
  if (rows[0]?.calc === 'percent-of-basic' || rows[0]?.calc === 'balance') return 'The first line is the basic: give it an amount or a percentage of the CTC';
  if (balances.length > 1 || balances.some((r) => r.kind !== 'earning')) return 'Only one line can take the balance, and it must be an earning';
  return null;
}

export const settingsSchema = y.object({
  codePrefix: y.string().trim().uppercase().matches(/^[A-Z]{1,6}$/, `Capital letters only, at most ${S.prefixMax}`).default(''),
  codeDigits: whole(2, 8),
  nextCode: whole(1, 99_999_999),
  defaultNoticeDays: whole(0, 365),
  probationMonths: whole(0, 24),
  weeklyOffDays: y.array().of(y.string().required()).max(6, 'Keep at least one working day in the week').required(),
  hoursPerDay: y.number().nullable().default(null).min(0.25, 'Use 0.25 to 24 hours').max(24, 'Use 0.25 to 24 hours'),
  country: y.string().default(''),
  leaveYearStartMonth: y.string().required('Choose a month'),
  backdateDays: whole(0, 90, 'Choose 0 to 90 days'),
  trackingStartYear: whole(2000, 2100).notRequired().nullable().default(null),
  payTiming: y.string().required(),
  payDay: whole(1, 31, 'Choose a day from 1 to 31'),
  draftLeadDays: whole(0, 25, 'Choose 0 to 25 days'),
  runFromDay: whole(1, 31, 'Choose a day from 1 to 31').notRequired().nullable().default(null),
  autoDraft: y.boolean().required(),
  managerDecides: y.boolean().required(),
  emailPayslips: y.boolean().required(),
  timeZone: y.string().default(''),
  payslipAddress: y.string().trim().max(400, 'Keep it under 400 characters').default(''),
  payslipContact: y.string().trim().max(160, 'Keep it under 160 characters').default(''),
  staffPolicies: y.array().of(y.string().required()).required(),
  targetReminders: y.boolean().required(),
  targetRemindBefore: whole(0, 28, 'Choose 0 to 28 days'),
  targetRemindAfter: whole(0, 28, 'Choose 0 to 28 days'),
  salaryTemplate: y.array().of(templateRow).max(S.templateMax, `At most ${S.templateMax} pay lines`).required()
    .test('template', (rows, context) => {
      const problem = templateProblem(rows);
      return problem === null || context.createError({ message: problem });
    }),
});

/** A row of the form as the template keeps it. */
export const toLine = (row: { label: string; kind: TemplateLine['kind']; calc: Calc; amount?: number | null; targetLinked: boolean }): TemplateLine => ({
  label: row.label, kind: row.kind, ...(row.calc === 'fixed' ? {} : { calc: row.calc }),
  amount: row.calc === 'balance' ? 0 : row.amount ?? 0, ...(row.targetLinked ? { targetLinked: true } : {}),
});
