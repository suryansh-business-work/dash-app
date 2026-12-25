/** The Finance forms' checks, the same limits the server enforces (server/src/rules.rs). */
import { dates, rules, y, type FileValue } from '@dashapp/platform-ui';

/** An amount of at least `min`; `say` when it is missing, no number or too small. */
export const amount = (min: number, say: string) => rules.money().typeError(say).required(say).min(min, say);
/** A percentage from 0 to `max`. */
export const pct = (max: number) => {
  const say = `Enter a percentage from 0 to ${max}.`;
  return y.number().typeError(say).required(say).min(0, say).max(max, say);
};
/** Words that must be there. */
export const words = (missing: string, max = 500, min = 1) => y.string().trim().required(missing).min(min, missing).max(max);
/** A day that must be there. */
export const day = (missing: string) => rules.day().required(missing);
const choice = (...values: string[]) => y.string().oneOf(values).required();
/** A field that is not on the screen now: what was typed there before does not count. */
const gone = y.mixed().transform(() => undefined);

/** One note or reference. */
export const noteSchema = (missing: string, max = 500) => y.object({ note: words(missing, max) });

/** How money that went out ended: paid needs the bank's reference, failed a reason when `missing` is given. */
export const outcomeSchema = (missing?: string) =>
  y.object({
    outcome: y.string().required(),
    reference: rules.text(200).when('outcome', ([outcome], s) => (outcome === 'paid' ? s.required('Enter the bank reference.') : s)),
    note: rules.text(500).when('outcome', ([outcome], s) => (missing && outcome === 'failed' ? s.required(missing) : s)),
  });

/** An account number as banks read it: spaces and dashes do not count. */
const plain = (number: string) => number.replace(/[\s-]/g, '').toUpperCase();

/** FOOD_AND_BEVERAGE from "Food and beverage". */
export const toOptionKey = (raw: string): string =>
  raw.trim().toUpperCase().replace(/[^A-Z0-9]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 60);

/** Deciding a withdrawal of `requested`; an account nobody `verified` must be confirmed. */
export const withdrawalSchema = (requested: number, verified: boolean) =>
  y.object({
    decision: choice('approve', 'partial', 'reject'),
    approvedAmount: y.number().when('decision', ([decision]) => (decision === 'partial'
      ? amount(1, 'Enter the amount to approve (at least 1).').lessThan(requested, 'A partial approval is less than what was asked for.')
      : gone)),
    reason: rules.text(500).when('decision', ([decision], s) => (decision === 'approve' ? s : s.required('Say why: the payee reads this.').min(3, 'Say why: the payee reads this.'))),
    acknowledgeUnverifiedAccount: y.boolean().required().when('decision', ([decision], s) => (verified || decision === 'reject' ? s : s.isTrue('Confirm you checked this account: it is not verified.'))),
  });

/** Reviewing a release of `requested`, for work that brought in `collected` (null: nobody knows). */
export const releaseSchema = (requested: number, collected: number | null) =>
  y.object({
    status: choice('approved', 'rejected'),
    approvalType: choice('full', 'partial'),
    approvedAmount: y.number().when(['status', 'approvalType'], ([status, type]) => (status === 'approved' && type === 'partial'
      ? amount(0, 'Approved amount is required.').max(requested, 'Cannot exceed the requested amount.')
      : gone)),
    approvalReason: rules.text(1000).when(['status', 'approvalType'], ([status, type], s) => (status === 'approved' && type === 'full' ? s : s.required('A reason is required.'))),
    fundingNote: rules.text(2000).when(['status', 'approvalType', 'approvedAmount'], ([status, type, part], s) => (
      status === 'approved' && collected !== null && (type === 'partial' ? part : requested) > collected
        ? s.required('Say who funds the shortfall (at least 10 characters).').min(10, 'Say who funds the shortfall (at least 10 characters).')
        : s)),
  });

export const TRANSFER_CATEGORIES = [
  { value: 'salary', label: 'Salary' },
  { value: 'refund', label: 'Refund' },
  { value: 'reimbursement', label: 'Reimbursement' },
  { value: 'adjustment', label: 'Adjustment' },
  { value: 'other', label: 'Other' },
] as const;

/** A field of an account typed in here; `needed` says for which method it is asked. */
const typed = (missing: string, needed: (method: string) => boolean) =>
  rules.text(120).when(['accountId', 'method'], ([known, method], s) => (!known && needed(method) ? s.required(missing) : s));
const bank = (method: string) => method !== 'upi';

/** Whether the number and the bank's code are right for the country, the server says: they carry their own checks. */
export const transferSchema = y.object({
  accountId: rules.text(),
  recipient: words('Choose who receives the money.', 120),
  recipientEmail: rules.email(),
  method: y.string().required(),
  accountHolder: typed('Enter the name on the account.', bank),
  accountNumber: typed('Enter the number.', bank),
  accountNumberConfirm: rules.text(120).when(['accountId', 'method', 'accountNumber'], ([known, method, number], s) => (!known && bank(method) && number
    ? s.test('same', 'The two numbers do not match.', (again) => plain(again) === plain(number))
    : s)),
  ifsc: typed("Enter the bank's code.", (method) => bank(method) && method !== 'iban').uppercase(),
  upiId: typed('Enter the UPI ID.', (method) => method === 'upi'),
  acknowledgeCustom: y.boolean().required().when('accountId', ([known], s) => (known ? s : s.isTrue('Confirm you checked this account with the recipient.'))),
  amount: amount(1, 'Enter an amount of at least 1.'),
  category: y.string().oneOf(TRANSFER_CATEGORIES.map((c) => c.value), 'Choose a category.').required(),
  reason: words('Say why this money is sent.', 300, 3),
  notes: rules.text(1000),
  supportingReference: rules.text(120),
  supportingUrl: rules.url(),
});

/** A pay date from today up to 60 days ahead. */
export const payrollReleaseSchema = (today: string) =>
  y.object({
    payOn: day('Pick a pay date.')
      .test('past', 'The pay date cannot be in the past.', (d) => d >= today)
      .test('far', 'Pick a date within 60 days.', (d) => !dates.isDay(d) || d <= dates.addDays(today, 60)),
    note: rules.text(500),
  });

export const paymentRefundSchema = (left: number) => {
  const most = `At most ${left.toFixed(2)} is left to refund.`;
  return y.object({
    amount: amount(0.01, 'Enter an amount greater than 0.').max(left, most),
    note: words('Say why this is refunded.', 500, 3),
    mode: choice('to-source', 'bank-transfer', 'upi', 'cash', 'manual'),
    kind: choice('order', 'cancellation', 'goodwill', 'other'),
    cancelled: y.number().when('kind', ([kind]) => (kind === 'cancellation' ? amount(0.01, 'Enter what the cancelled part is worth.').max(left, most) : gone)),
  });
};

export const orderRefundSchema = (left: number) =>
  y.object({ amount: amount(0.01, 'Enter an amount greater than 0.').max(left, `At most ${left.toFixed(2)} is left to refund.`), note: words('Say why this is refunded.') });

/** The customer reads the note when they get nothing back: a rejection, or a case with nothing to refund. */
export const failedReviewSchema = (refundable: boolean) =>
  y.object({
    decision: choice('approved', 'rejected'),
    note: rules.text(1000).when('decision', ([decision], s) => (refundable && decision === 'approved' ? s : s.required('Add a note: the customer reads it.'))),
  });

export const failedRefundSchema = y.object({ reference: rules.text(200), note: words('Say why this is refunded.', 500, 3) });

/** What a person found at the bank about an account, and about a payment nobody answered for. */
export const accountCheckSchema = y.object({
  outcome: choice('verified', 'failed'),
  registeredName: rules.text(200).when('outcome', ([outcome], s) => (outcome === 'verified' ? s.required('Enter the name the bank holds.') : s)),
  reference: rules.text(200),
  note: rules.text(500).when('outcome', ([outcome], s) => (outcome === 'failed' ? s.required('Say what is wrong.') : s)),
});
export const settlePaymentSchema = y.object({
  outcome: choice('received', 'failed'),
  reference: rules.text(200).when('outcome', ([outcome], s) => (outcome === 'received' ? s.required('Enter the bank reference.') : s)),
  note: words('Say where you looked.'),
});

/** The steps of a refund: `needed` when the step has to be explained. */
export const refundStepSchema = (needed: boolean) => y.object({ reference: rules.text(200), note: needed ? words('Say why.') : rules.text(500) });
/** The steps of salaries: what a step `needs`. */
export const salaryStepSchema = (needs?: 'reference' | 'note') =>
  y.object({ reference: needs === 'reference' ? words('Enter the bank reference.', 200) : rules.text(200), note: needs === 'note' ? words('Say why, in at least 3 characters.', 500, 3) : rules.text(500) });

/** A claim of `claimed`: less may be approved, with a word on why. */
export const claimReviewSchema = (claimed: number) => y.object({
  decision: choice('approved', 'rejected'),
  approvedAmount: y.number().when('decision', ([decision]) => (decision === 'approved' ? amount(0.01, 'Enter an amount greater than 0.').max(claimed, 'Cannot be more than was claimed.') : gone)),
  note: rules.text(1000).when(['decision', 'approvedAmount'], ([decision, part], s) => (
    decision === 'rejected' ? s.required('Say why: the employee reads this.') : part < claimed ? s.required('Say why it is less: the employee reads this.') : s)),
});
export const claimPaySchema = y.object({ paidOn: day('Pick the day it was paid.'), reference: rules.text(200) });

const cents = (x: number) => Math.round(x * 100);
type Split = { commission: number | null; tax: number | null; amount?: number | null; breakdown: Array<{ amount: number }> };
/** Earned, less commission and tax, is the amount; left empty when nobody knows. */
const earned = () => rules.money().typeError('Enter a number.').test('split', 'This, less commission and tax, is not the amount.', (gross, { parent, createError }) => {
  const row = parent as Split;
  const kept = (row.commission ?? 0) + (row.tax ?? 0);
  if (gross === null || gross === undefined) return kept > 0 ? createError({ message: 'Enter what was earned before commission and tax.' }) : true;
  const amount = row.breakdown.length > 0 ? row.breakdown.reduce((sum, p) => sum + p.amount, 0) : row.amount;
  return !amount || cents(gross - kept) === cents(amount);
});

/** Several payees asked to be paid together; a row with parts asks for what they add up to. */
export const askSchema = y.object({
  title: words('Name the request (up to 120 characters).', 120),
  terms: rules.text(5000),
  periodStart: rules.day(),
  periodEnd: rules.day().when('periodStart', ([start], s) => (start ? s.test('order', 'The end is before the start.', (end) => !end || end >= start) : s)),
  rows: y.array(y.object({
    payee: words('Name the payee.', 200),
    payeeEmail: rules.email(),
    kind: y.string().required(),
    description: rules.text(500),
    collected: rules.money().typeError('Enter a number.'),
    gross: earned(),
    commission: rules.money().typeError('Enter a number.'),
    tax: rules.money().typeError('Enter a number.'),
    breakdown: y.array(y.object({ label: words('Name each part.', 120), amount: y.number().typeError('Enter a number.').required('Enter a number.') })).max(20).required(),
    amount: y.number().when('breakdown', ([parts]) => (parts.length ? gone : amount(0.01, 'Enter an amount greater than 0.'))),
  })).min(1).max(100).required(),
});

// ---- Profit ----

const count = () => rules.whole(0, 1_000_000);
const any = () => y.number().typeError('Enter a number.').min(0).default(0);
export const profitSchema = y.object({
  name: rules.text(120),
  entries: y.array(y.object({
    label: rules.text(120),
    unitPrice: any(), priceIncludes: y.string().required(), units: count(), freeUnits: count(), batches: count(),
    taxPct: any(), platformFeePct: any(), channelCutPct: any(), supplierAmount: any(), supplierCommissionPct: any(), partnerCommissionPct: any(),
    expenses: y.array(y.object({ label: words('Name the expense.', 120), amount: any(), borneBy: choice('business', 'partner', 'supplier') })).required(),
  })).min(1).required(),
});

// ---- Invoices ----

const quantity = 'Enter a quantity above 0, with up to 3 decimals.';
export const invoiceSchema = y.object({
  customer: words('Say who the invoice is for.', 200),
  customerEmail: rules.email(),
  customerPhone: rules.phone(),
  customerTaxId: rules.text(60),
  billingAddress: rules.text(1000),
  reference: rules.text(200),
  paymentUrl: rules.url(),
  issueDate: rules.day(),
  dueDate: rules.day().when('issueDate', ([issue], s) => (issue ? s.test('order', 'The due day is before the invoice.', (due) => !due || due >= issue) : s)),
  items: y.array(y.object({
    description: words('Say what this line is for.', 300),
    unit: rules.text(20),
    quantity: y.number().typeError(quantity).required(quantity).moreThan(0, quantity).max(1_000_000, quantity)
      .test('decimals', quantity, (n) => Math.round(n * 1000) / 1000 === n),
    unitPrice: amount(0, 'Enter a price of 0 or more.'),
    discountPct: pct(100),
    tax: rules.text(100),
    hsn: y.string().trim().default('').matches(/^(\d{4,8})?$/, 'A code has 4 to 8 digits.'),
  })).min(1, 'Add at least one line.').required(),
  taxInclusive: y.boolean().required(),
  terms: rules.text(4000),
  notes: rules.text(4000),
  placeOfSupply: rules.text(2),
});
export const issueSchema = y.object({ issueDate: day('Pick a day.'), send: y.boolean().required(), message: rules.text(2000) });
export const sendInvoiceSchema = y.object({ to: rules.email().required("Enter the customer's email address."), message: rules.text(2000) });
export const takePaymentSchema = y.object({
  amount: amount(0.01, 'Enter an amount greater than 0.'), method: y.string().required(), paidOn: day('Pick a day.'), reference: rules.text(200), receipt: y.boolean().required(),
});
export const matchSchema = y.object({ payment: y.string().required('Choose a payment.'), amount: amount(0.01, 'Enter an amount greater than 0.') });

/** An expense with `refunded` already received back. */
/** An invoice that repeats: what it says and when it comes. */
export const planSchema = invoiceSchema.shape({
  every: choice('weekly', 'monthly', 'quarterly', 'yearly'),
  startDate: day('Pick the first day.'),
  endDate: rules.day().when('startDate', ([start], s) => (start ? s.test('order', 'The last day is before the first one.', (end) => !end || end >= start) : s)),
});
const worth = 'Enter a rate greater than 0.';
export const rateSchema = y.object({
  currency: y.string().trim().uppercase().required('Write the three letters of the currency.').matches(/^[A-Z]{3}$/, 'Write the three letters of the currency.'),
  day: day('Pick the day the rate starts.'),
  rate: y.number().typeError(worth).required(worth).min(0.000001, worth).max(1_000_000, 'At most 1,000,000.'),
});
export const billPaidSchema = y.object({ paidOn: day('Pick the day it was paid.') });

export const ledgerSchema = (refunded: number) =>
  y.object({
    description: words('Say what it was for.', 1000),
    date: day('Pick a spend date.'),
    category: y.string().required('Pick a category.'),
    amount: amount(0.01, 'Enter an amount greater than 0.').min(Math.max(refunded, 0.01), refunded ? 'Cannot be less than the refunds already recorded.' : 'Enter an amount greater than 0.'),
    vendor: rules.text(200),
    paymentMethod: y.string().required('Pick a payment method.'),
    reference: rules.text(200),
    attachment: y.array(y.mixed().required()).default([]),
    relatedType: rules.text(),
    relatedTo: rules.text(200).when('relatedType', ([type], s) => (type ? s.required('Say which one it was spent on.') : s)),
    relatedRecord: rules.text(),
    paidBy: rules.text(200),
    costCentre: rules.text(),
    dueDate: rules.day(),
    compensationMethod: rules.text(),
    compensatedAmount: rules.money().typeError('Enter an amount of 0 or more.').default(0).when('amount', ([whole], s) => (whole > 0 ? s.max(whole, 'Cannot be more than the expense.') : s)),
    compensationDate: rules.day(),
    compensationReference: rules.text(200),
    compensationRejected: y.boolean().required(),
  });

export const ledgerRefundSchema = (left: number) =>
  y.object({
    date: day('Enter a valid refund date.'),
    amount: amount(0.01, 'Refund amount must be greater than 0.').max(left, 'Refund cannot exceed the remaining expense amount.'),
    note: rules.text(300),
  });

export const optionSchema = y.object({
  key: y.string().trim().required('Use letters or digits.').max(60).transform(toOptionKey),
  label: words('Label is required.', 120),
  sortOrder: y.number().integer('Use a whole number.').typeError('Use a whole number.').default(0),
  active: y.boolean().required(),
});

/** The tax registration of any country. Whether its number is right, the server says: each country has its own check. */
export const taxSchema = y.object({
  taxKind: rules.text(),
  taxName: words('Name the tax, like GST or VAT.', 30),
  gstRegistered: y.boolean().required(),
  gstin: rules.text(60).uppercase().when(['gstRegistered', 'taxName'], ([on, name], s) => (on ? s.required(`Enter the ${name} number to turn ${name} on.`) : s)),
  gstPct: pct(50),
});

export const deductionsSchema = y.object({
  priceIncludes: choice('both', 'tax', 'commission', 'none'),
  platformFeePct: pct(30),
  partnerCommissionPct: pct(100),
  partnerCommissionDefault: y.boolean().required(),
  supplierCommissionPct: pct(100),
  productCommissionPct: pct(50),
  channelCutPct: pct(10),
  cancellationDeductionPct: pct(100),
});

const least = () => rules.whole(0, 1_000_000);
export const minimumsSchema = y.object({ minWithdrawalPartner: least(), minWithdrawalSupplier: least(), minWithdrawalAffiliate: least(), minWithdrawalContractor: least() });

const when = () => choice('immediate', 'weekly', 'month-end');
export const scheduleSchema = y.object({
  partnerPayoutMode: when(),
  supplierPayoutMode: when(),
  payoutDay: choice('mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'),
  payoutTime: y.string().required().matches(/^([01]\d|2[0-3]):[0-5]\d$/, 'Use a 24-hour time, like 18:00.'),
  payoutsTo: choice('bank', 'wallet'),
});

export const rentalCloseSchema = y.object({
  outcome: choice('returned', 'damaged', 'released'),
  damageClaim: y.number().when('outcome', ([outcome]) => (outcome === 'damaged' ? amount(0.01, 'Enter what the damage costs.') : gone)),
  notes: rules.text(2000),
});

export const rentalPhotosSchema = y.object({
  files: y.array().of(y.mixed<FileValue>().required()).default([]).min(1, 'Choose at least one photo.'),
  note: rules.text(500),
});
export const rentalThingSchema = y.object({
  name: words('Enter a name.', 200),
  stock: rules.whole(0, 100_000),
  rentPerDay: amount(0, 'Enter an amount of 0 or more.'),
  deposit: amount(0, 'Enter an amount of 0 or more.'),
  owner: rules.text(200),
  ownerEmail: rules.email(),
  notes: rules.text(2000),
  paused: y.boolean().required(),
});
export const rentalPaymentSchema = y.object({ payment: rules.text(64) });

export const rentalSettingsSchema = y.object({
  rentalsEnabled: y.boolean().required(),
  rentalCommissionPct: pct(100),
  rentalCutoffHours: rules.whole(0, 168),
  rentalAutoReleaseDays: rules.whole(1, 60),
  rentRefundableOnCancel: y.boolean().required(),
  depositRefundable: y.boolean().required(),
  rentalTerms: rules.text(50_000),
});

/** A figure the organization enters itself, and its value in a month. */
export const figureSchema = y.object({
  label: words('Name the figure (up to 80 letters and digits).', 80),
  unit: choice('number', 'money', 'pct'),
  group: rules.text(40),
  meaning: rules.text(500),
  formula: rules.text(500),
  month: y.string().required('Pick a month.').matches(/^\d{4}-\d{2}$/, 'Pick a month.'),
  value: y.number().typeError('Enter a number.'),
});

const spare = () => rules.money().typeError('Enter an amount of 0 or more.').default(0);
export const startupSettingsSchema = y.object({ cashInBank: spare(), fixedExpensesMonthly: spare(), adSpend: spare() });

/** An alert rule: where it goes must suit its channel (the server checks the same). */
export const alertRuleSchema = y.object({
  name: words('Name this alert.', 120),
  event: y.string().required('Choose when it goes out.'),
  channel: choice('email', 'slack', 'whatsapp'),
  destination: y.string().trim().max(200).default('').when('channel', ([channel], s) => {
    if (channel === 'slack') return s.required('Choose a Slack channel.');
    if (channel === 'whatsapp') return s.matches(/^\+?\d{8,15}$/, 'Enter a WhatsApp number with its country code.');
    return s.matches(/^\S+@\S+$/, 'Enter an email address.');
  }),
  minAmount: y.number().typeError('Enter an amount.').min(0, 'Enter 0 or more.').nullable().transform((value, raw) => (raw === '' || raw == null ? null : value)).default(null),
  enabled: y.boolean().required(),
});
