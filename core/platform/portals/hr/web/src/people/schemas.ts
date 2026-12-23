/**
 * The employee forms' rules: the same ones the HR desk re-checks on every write, so anything it would refuse is marked
 * here first, on the field that is wrong. What is left empty is left out of what the schema gives.
 */
import { dates, orgCurrency, rules, y, type InferType } from '@dashapp/platform-ui';
import type { CompTotals, LineKind } from '../api.ts';
import { optional, reasonRule } from '../rules.ts';
import { contactLine, hasNumber, type ContactValues } from './contact.ts';

export const EMPLOYEE_LIMITS = {
  nameMax: 60,
  titleMax: 120,
  departmentMax: 80,
  locationMax: 80,
  addressMax: 500,
  relationMax: 40,
  codeMax: 24,
  componentsMax: 20,
  componentLabelMax: 60,
  amountMax: 100_000_000,
  noticeDaysMax: 365,
  bankNameMax: 80,
  minAgeYears: 14,
} as const;
const L = EMPLOYEE_LIMITS;

export const MSG = {
  required: 'This field is required',
  dateInvalid: 'Choose a valid date',
  emailInvalid: 'Enter a valid email address',
  phoneInvalid: 'Enter 6 to 15 digits',
  probationBeforeJoining: 'Probation must end on or after the joining date',
  noticeInvalid: `Enter whole days from 0 to ${L.noticeDaysMax}`,
  codeInvalid: 'Use letters, digits and dashes',
  rateInvalid: 'Enter a rate above zero',
  portalsRequired: 'Choose at least one portal',
  payLabelRequired: 'Name this pay line',
  amountInvalid: `Enter an amount from 0 to ${L.amountMax}`,
  earningRequired: 'Add at least one earning above zero',
  payLinesMax: `At most ${L.componentsMax} pay lines`,
  targetOnlyEarning: 'Only an earning can be linked to targets',
  currencyInvalid: 'Use a 3-letter currency code',
  ifscInvalid: 'Enter a valid bank code (IFSC, sort code, routing number, SWIFT or IBAN)',
  panInvalid: 'Enter a valid tax ID (4 to 30 letters or digits)',
  uanInvalid: 'Enter a valid social security or pension number (4 to 30 letters or digits)',
  accountNumberInvalid: 'Account number is 6 to 18 digits',
  holderRequired: 'Enter the name on the account',
  lastDayBeforeResignation: 'The last working day cannot be before the resignation date',
  lastDayBeforeJoining: 'The last working day cannot be before the joining date',
  rejoinAfterExit: 'The new joining date must be after the last working day',
  futureNotAllowed: 'Choose today or an earlier date',
  payBeforeJoining: 'Pay cannot start before the joining date',
  dateOfBirth: `Must be at least ${L.minAgeYears} years old.`,
  reasonRequired: 'Say why this changes',
  handOverRequired: 'Choose who they report to next',
  contactNameRequired: 'Say who to call',
  contactPhoneRequired: 'Add their phone number, 6 to 15 digits',
  contactNoBrackets: 'Leave out brackets',
} as const;

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const PHONE = /^\+?[\d\s-]{6,20}$/;
const ACCOUNT_NUMBER = /^\d{6,18}$/;
/** IDs of any country: letters and digits, which may be set apart by spaces, dots, slashes and hyphens. */
const IFSC = /^[A-Z0-9][A-Z0-9 ./-]{3,33}$/;
const PAN = /^[A-Z0-9][A-Z0-9 ./-]{3,29}$/;
const UAN = PAN;
const CODE = /^[A-Za-z0-9-]*$/;
const CURRENCY = /^[A-Za-z]{3}$/;

const shaped = (shape: RegExp, message: string) => optional().matches(shape, message);
const day = () => optional().test('day', MSG.dateInvalid, (v) => !v || dates.isDay(v));
const needed = () => day().required(MSG.dateInvalid);
const isPhone = (v: string) => PHONE.test(v) && v.replace(/\D/g, '').length >= 6 && v.replace(/\D/g, '').length <= 15;
const phone = () => optional().test('phone', MSG.phoneInvalid, (v) => !v || isPhone(v));

// ---- Personal ----

export type PersonalValues = ContactValues & { name: string; phone: string; personalEmail: string; dateOfBirth: string; gender: string; address: string; permanentAddress: string };
export const EMPTY_PERSONAL: PersonalValues = {
  name: '', phone: '', personalEmail: '', dateOfBirth: '', gender: '', address: '', permanentAddress: '', contactName: '', contactRelation: '', contactPhone: '',
};

const personalShape = (today: string) => ({
  name: optional(L.nameMax * 2).required(MSG.required),
  phone: phone(),
  personalEmail: shaped(EMAIL, MSG.emailInvalid).lowercase(),
  dateOfBirth: day().test('age', MSG.dateOfBirth, (v) => !v || !dates.isDay(v) || yearsBetween(v, today) >= L.minAgeYears),
  gender: optional(),
  address: optional(L.addressMax),
  permanentAddress: optional(L.addressMax),
  // An emergency contact needs a name and a number; an older one kept in one box may have the number in it.
  contactName: optional(L.nameMax * 2).test('who', MSG.contactNameRequired, function who(v) { return !!v || !contactLine(this.parent); }),
  contactRelation: optional(L.relationMax).matches(/^[^()]*$/, MSG.contactNoBrackets),
  contactPhone: phone().test('number', MSG.contactPhoneRequired, function number(v) { return !!v || !contactLine(this.parent) || hasNumber(this.parent.contactName); }),
});

export const personalSchema = (today: string = dates.todayKey()) => y.object(personalShape(today));

/** The personal details as the API takes them: the emergency contact in one line. */
export const personalBody = <T extends Partial<ContactValues>>({ contactName, contactRelation, contactPhone, ...rest }: T) =>
  ({ ...rest, emergencyContact: contactLine({ contactName, contactRelation, contactPhone }) || undefined });

/** Whole years from one day to another, the way a birthday counts them. */
export function yearsBetween(from: string, to: string): number {
  const [fy, fm, fd] = from.split('-').map(Number) as [number, number, number];
  const [ty, tm, td] = to.split('-').map(Number) as [number, number, number];
  return ty - fy - (tm < fm || (tm === fm && td < fd) ? 1 : 0);
}

// ---- Job ----

export type JobValues = {
  jobTitle: string; department: string; location: string; managerId: string; employmentType: string; probationEndDate: string; noticePeriodDays: string;
};

/** The job block; probation ends on or after the joining date, the one on record or the one of the same form. */
const jobShape = (joined?: string) => ({
  jobTitle: optional(L.titleMax).required(MSG.required),
  department: optional(L.departmentMax),
  location: optional(L.locationMax),
  managerId: optional(),
  employmentType: optional().required('Choose an employment type'),
  probationEndDate: day().test('probation', MSG.probationBeforeJoining, function probation(v) { return !v || !(v < (joined ?? this.parent.joinDate)); }),
  noticePeriodDays: rules.whole(0, L.noticeDaysMax, MSG.noticeInvalid),
});

/** A job change of someone who joined on `joined`, dated today or earlier. */
export const jobChangeSchema = (joined: string, today: string = dates.todayKey()) => y.object({
  ...jobShape(joined),
  reason: y.string().required(),
  effectiveDate: needed().test('past', MSG.futureNotAllowed, (v) => !(v > today)),
  note: optional(),
});

/** A rehire: the whole job from the new joining date (after the last working day, '' when none is on record), and why. */
export const rehireSchema = (lastWorkingDay: string) => y.object({
  ...jobShape(),
  joinDate: needed().test('after', MSG.rejoinAfterExit, (v) => !(v <= lastWorkingDay)),
  reason: reasonRule(MSG.reasonRequired),
  restoreAccess: y.boolean(),
});

// ---- Pay ----

export type PayLineValues = { label: string; kind: LineKind; amount: string; targetLinked: boolean };
export type PayValues = { currency: string; effectiveFrom: string; reason: string; note: string; lines: PayLineValues[]; payType: string; basis: string; rate: string };
export const emptyLine = (label = ''): PayLineValues => ({ label, kind: 'earning', amount: '', targetLinked: false });
export const emptyPay = (effectiveFrom = '', reason = 'revision'): PayValues => ({ currency: orgCurrency(), effectiveFrom, reason, note: '', lines: [emptyLine('Basic')], payType: '', basis: '', rate: '' });
/** Is pay of this kind a rate for the time worked, without monthly lines? */
export const byRate = (basis: unknown) => basis === 'day' || basis === 'hour';

const payLine = y.object({
  label: optional(L.componentLabelMax).required(MSG.payLabelRequired),
  kind: y.string().required(),
  amount: y.number().typeError(MSG.amountInvalid).required(MSG.amountInvalid).min(0, MSG.amountInvalid).max(L.amountMax, MSG.amountInvalid),
  targetLinked: y.boolean().transform((v: boolean) => v || undefined)
    .test('earning', MSG.targetOnlyEarning, function earning(v) { return !v || this.parent.kind === 'earning'; }),
});

export const paySchema = () => y.object({
  currency: shaped(CURRENCY, MSG.currencyInvalid).uppercase().required(MSG.currencyInvalid),
  // Inside a hire, never before the joining date.
  effectiveFrom: needed().test('joined', MSG.payBeforeJoining, function joined(v) { return !(v < this.from?.[1]?.value.joinDate); }),
  reason: y.string().required(),
  note: optional(),
  payType: optional(),
  /** Follows the pay type; it is not sent. */
  basis: optional(),
  rate: rules.money().max(L.amountMax, MSG.amountInvalid).when('basis', ([basis], rate) => (byRate(basis) ? rate.required(MSG.rateInvalid).moreThan(0, MSG.rateInvalid) : rate.transform(() => undefined))),
  lines: y.array().of(payLine).required().when('basis', ([basis], lines) => (byRate(basis) ? lines.transform(() => []) : lines.max(L.componentsMax, MSG.payLinesMax)
    // What is wrong in a line comes first.
    .test('earning', MSG.earningRequired, (all) => !all.every((line) => payLine.isValidSync(line)) || all.some((line) => line.kind === 'earning' && line.amount > 0)))),
});

/** Pay as the API takes it. */
export const payBody = <T extends { basis?: unknown }>({ basis: _basis, ...pay }: T) => pay;

/** The month's totals of pay lines as typed (unparseable amounts count as 0); the same sums the server keeps. */
export function payTotals(lines: ReadonlyArray<{ kind: LineKind; amount: string | number; targetLinked?: boolean }>): CompTotals {
  const sum = (pick: (l: { kind: LineKind; targetLinked?: boolean }) => boolean) =>
    Math.round(lines.filter(pick).reduce((s, l) => s + (Number(l.amount) || 0), 0) * 100) / 100;
  const fixed = sum((l) => l.kind === 'earning' && !l.targetLinked);
  const variable = sum((l) => l.kind === 'earning' && !!l.targetLinked);
  const deductions = sum((l) => l.kind === 'deduction');
  const employer = sum((l) => l.kind === 'employer');
  const gross = Math.round((fixed + variable) * 100) / 100;
  return { fixed, variable, deductions, employer, gross, net: Math.round((gross - deductions) * 100) / 100, annualCtc: Math.round((gross + employer) * 12 * 100) / 100 };
}

// ---- Bank ----

export type BankValues = { accountName: string; accountNumber: string; ifsc: string; bankName: string; pan: string; uan: string };
export const EMPTY_BANK: BankValues = { accountName: '', accountNumber: '', ifsc: '', bankName: '', pan: '', uan: '' };

/** Bank and statutory details. `account` (the bank dialog) needs the account; in a hire all is optional, but half an account is none. */
const bankShape = (account: boolean) => {
  const whole = (part: ReturnType<typeof optional>, message: string) => part.test('whole', message, function whole(v) {
    const { accountName, accountNumber, ifsc } = this.parent as Partial<BankValues>;
    return !!v || !(account || accountName || accountNumber || ifsc);
  });
  return {
    accountName: whole(optional(L.nameMax * 2), MSG.holderRequired),
    accountNumber: whole(shaped(ACCOUNT_NUMBER, MSG.accountNumberInvalid), MSG.accountNumberInvalid),
    ifsc: whole(shaped(IFSC, MSG.ifscInvalid).uppercase(), MSG.ifscInvalid),
    bankName: optional(L.bankNameMax),
    pan: shaped(PAN, MSG.panInvalid).uppercase(),
    uan: shaped(UAN, MSG.uanInvalid).uppercase(),
  };
};

/** The bank dialog: the account and why it changes. */
export const bankChangeSchema = () => y.object({ ...bankShape(true), reason: reasonRule(MSG.reasonRequired) });

// ---- Account ----

export type AccountValues = { role: string; portals: string[] };
export const accountShape = {
  role: y.string().oneOf(['member', 'admin'] as const).required(),
  portals: y.array().of(y.string().required()).required().min(1, MSG.portalsRequired),
};

// ---- Hire ----

export type HireValues = PersonalValues & JobValues & {
  candidateId: string; member?: string; employeeCode: string; email: string; joinDate: string; includePay: boolean; compensation: PayValues; bank: BankValues;
  askAccount: boolean; account: AccountValues;
};

/** The whole hire: a valid code, the personal details, the job, pay only when added now, bank. */
export const hireSchema = (today: string = dates.todayKey()) => y.object({
  candidateId: optional(),
  employeeCode: optional(L.codeMax).matches(CODE, MSG.codeInvalid).uppercase(),
  ...personalShape(today),
  email: shaped(EMAIL, MSG.emailInvalid).lowercase().required(MSG.emailInvalid),
  ...jobShape(),
  joinDate: needed(),
  includePay: y.boolean().required(),
  compensation: y.mixed().when('includePay', ([on]) => (on ? paySchema() : y.mixed().strip())),
  bank: y.object(bankShape(false)),
  /** What Admin is asked for; nothing when they have an account or get one later. */
  askAccount: y.boolean().required(),
  /** Only fills in the work email. */
  member: y.string().strip(),
  account: y.mixed().when('askAccount', ([on]) => (on ? y.object(accountShape) : y.mixed().strip())),
});

/** What a hire sends. */
export function hireBody({ includePay: _pay, askAccount: _ask, bank, compensation, ...rest }: InferType<ReturnType<typeof hireSchema>>) {
  return { ...personalBody(rest), compensation: compensation && payBody(compensation as PayValues), bank: Object.keys(bank).length > 0 ? bank : undefined };
}

// ---- Exit ----

/** An exit: the type, the dates (never before joining or the resignation), why, rehire eligibility and, for a manager, who takes their reports. */
export const exitSchema = (joinDate: string, hasReports = false) => y.object({
  exitType: optional().required('Choose an exit type'),
  resignationDate: day(),
  exitDate: needed()
    .test('resigned', MSG.lastDayBeforeResignation, function resigned(v) { return !(v < this.parent.resignationDate); })
    .test('joined', MSG.lastDayBeforeJoining, (v) => !(v < joinDate)),
  reason: optional(),
  eligibleForRehire: y.boolean().required(),
  removeAccess: y.boolean(),
  handOverTo: hasReports ? optional().required(MSG.handOverRequired) : optional(),
});
