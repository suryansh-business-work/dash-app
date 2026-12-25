/**
 * The forms' rules: the same limits and messages the Employee server checks, so a request it would refuse is
 * caught here first.
 */
import { dates, rules, y, type FileValue } from '@dashapp/platform-ui';

export const SPAN_MAX = 92;
const NOT_A_DAY = 'Use a YYYY-MM-DD date';
const dayKey = () => rules.day().required(NOT_A_DAY).test('day', NOT_A_DAY, (v) => dates.isDay(v));

export const leaveSchema = y.object({
  summary: rules.text(500).required('Say why you need the leave'),
  leaveType: y.string().required('Choose a leave type'),
  startDate: dayKey(),
  endDate: dayKey().when('startDate', ([start], s) => s
    .test('order', 'The last day cannot be before the first day', (end) => end >= start)
    .test('span', `One request can cover at most ${SPAN_MAX} days`, (end) => dates.calendarDays(start, end) <= SPAN_MAX)),
  /** '' for whole days; only a single date can be half. */
  halfDay: y.string().default('').when(['startDate', 'endDate'], ([start, end], s) => (start === end ? s : s.transform(() => ''))),
  handover: rules.text(1000),
});

const EMERGENCY = ['emergencyName', 'emergencyRelation', 'emergencyPhone'];
/** An emergency contact is whole or left out. */
const emergency = (max: number, message: string) =>
  rules.text(max).test('whole', message, (value, { parent }) => Boolean(value) || !EMERGENCY.some((key) => parent[key]));

export const contactSchema = y.object({
  phone: rules.text(40),
  personalEmail: rules.email().max(254),
  address: rules.text(500),
  permanentAddress: rules.text(500),
  emergencyName: emergency(120, 'Enter their name'),
  emergencyRelation: emergency(40, 'Say who they are to you'),
  emergencyPhone: emergency(20, 'Enter their phone number'),
});

export const aboutSchema = y.object({
  bio: rules.text(600),
  links: y.array().of(y.object({ label: rules.text(40).required('Name the link'), url: rules.url().required('Paste the link') })).required(),
  /** A new picture, '' to take the photo away, undefined to leave it. */
  photo: y.string(),
});

export const targetSchema = y.object({
  selfPercent: rules.whole(0, 100, 'Completion must be between 0 and 100'),
  achievedValue: y.number().nullable().default(null).min(0, 'Enter 0 or more'),
  selfComment: rules.text(2000).required('Say what you achieved').min(3, 'Say what you achieved'),
  achievements: y.array().of(y.object({ title: rules.text(120).required('Name it'), details: rules.text(2000) })).required(),
  goalResults: y.array().of(y.object({ goal: y.string().required(), achieved: y.number().nullable().default(null).min(0, 'Enter 0 or more') })).required(),
});

export const bankSchema = y.object({
  accountName: rules.text(120).required('Enter the name on the account').min(2, 'Enter the name on the account'),
  accountNumber: y.string().trim().required('Enter the account number').matches(/^\d{6,18}$/, 'Account number is 6 to 18 digits'),
  confirmNumber: y.string().trim().default('').oneOf([y.ref('accountNumber')], 'The two account numbers are not the same'),
  ifsc: y.string().trim().uppercase().required('Enter the IFSC').matches(/^[A-Z]{4}0[A-Z0-9]{6}$/, 'Enter a valid IFSC (e.g. HDFC0001234)'),
  bankName: rules.text(80),
  reason: rules.text(1000),
  proof: y.mixed<FileValue>().nullable().required('Upload a cancelled cheque or the first page of your passbook'),
});

const POSITIVE = 'Enter an amount greater than 0';
export const expenseSchema = y.object({
  description: rules.text(1000).required('Say what the money was spent on'),
  date: dayKey().test('past', 'The spend date cannot be in the future', (v) => v <= dates.todayKey()),
  category: y.string().required('Pick a category'),
  amount: rules.money().required(POSITIVE).moreThan(0, POSITIVE),
  merchant: rules.textOrNull(200),
  paymentMethod: rules.textOrNull(),
  billNumber: rules.textOrNull(120),
  bill: y.mixed<FileValue>().nullable().default(null),
  notes: rules.textOrNull(1000),
});
