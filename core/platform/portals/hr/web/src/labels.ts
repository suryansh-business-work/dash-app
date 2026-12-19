/** Words for the values HR records keep (the options of portal.json, with the tone their chips take). */
import type { FormOption, Tone } from '@dashapp/platform-ui';

type Labels = Record<string, string>;
export const label = (labels: Labels, value: unknown): string => (typeof value === 'string' && labels[value]) || (typeof value === 'string' ? value : '');

export const STATUS: Labels = { onboarding: 'Onboarding', active: 'Active', 'on-notice': 'On notice', exited: 'Exited' };
export const STATUS_TONE: Record<string, Tone> = { onboarding: 'info', active: 'good', 'on-notice': 'warn', exited: 'neutral' };
export const PAY_REASON: Labels = { hire: 'Hire', revision: 'Revision', promotion: 'Promotion', correction: 'Correction' };
export const LINE_KIND: Labels = { earning: 'Earning', deduction: 'Deduction', employer: 'Employer contribution' };
export const JOB_REASON: Labels = { promotion: 'Promotion', transfer: 'Transfer', 'role-change': 'Role change', 'manager-change': 'Manager change', correction: 'Correction' };

export const HISTORY: Labels = {
  hired: 'Hired',
  'personal-updated': 'Personal details updated',
  'contact-updated': 'Contact details updated by the employee',
  'job-changed': 'Job changed',
  'compensation-added': 'Pay revision added',
  'compensation-removed': 'Upcoming pay revision withdrawn',
  'bank-updated': 'Bank details updated',
  'bank-revealed': 'Full account number shown',
  'exit-scheduled': 'Exit recorded — serving notice',
  'exit-cancelled': 'Exit cancelled',
  exited: 'Exited',
  rehired: 'Rehired',
  'pay-rules-changed': 'Tax and deductions changed',
  'email-verified': 'Email address confirmed',
  'access-asked': 'Account and access',
};

export const LEAVE_STATUS: Labels = { pending: 'Waiting', approved: 'Approved', rejected: 'Declined', cancelled: 'Cancelled' };
export const LEAVE_TONE: Record<string, Tone> = { pending: 'warn', approved: 'good', rejected: 'bad', cancelled: 'neutral' };
export const HALF_DAY: Labels = { 'first-half': 'First half', 'second-half': 'Second half' };

export const RUN_STATUS: Labels = { draft: 'Draft', approved: 'Approved by HR', released: 'Released' };
export const RUN_TONE: Record<string, Tone> = { draft: 'warn', approved: 'info', released: 'good' };
/** What Finance says about paying a salary. */
export const PAYMENT: Labels = { waiting: 'To pay', held: 'Held by Finance', processing: 'Being paid', paid: 'Paid', failed: 'Payment failed' };
export const PAYMENT_TONE: Record<string, Tone> = { held: 'warn', processing: 'info', paid: 'good', failed: 'bad' };
export const ISSUE: Labels = {
  'no-compensation': 'No pay revision',
  'no-units': 'No time worked recorded',
  'no-tax-table': 'No tax table for this year',
  'no-bank': 'No bank account',
  'negative-net': 'Deductions exceed earnings',
  'unsupported-currency': 'Not in the organization’s currency',
  'pending-leave': 'Leave waiting for a decision',
  'target-not-reviewed': 'Target not reviewed yet',
};
/** Issues that stop a run from being approved until the salary is fixed or held. */
export const BLOCKING = new Set(['no-compensation', 'no-units', 'no-bank', 'negative-net', 'unsupported-currency']);
export const RUN_EVENT: Labels = {
  drafted: 'Prepared',
  recomputed: 'Worked out again',
  adjusted: 'Salary adjusted',
  held: 'Salary held',
  'released-hold': 'Hold removed',
  approved: 'Approved by HR',
  returned: 'Sent back to draft',
  released: 'Released',
};

export const MANAGER_ANSWER: Labels = { approved: 'Approved', declined: 'Declined' };

export const BANK_STATUS: Labels = { pending: 'Waiting for HR', approved: 'Approved', rejected: 'Declined', withdrawn: 'Taken back' };
export const BANK_TONE: Record<string, Tone> = { pending: 'warn', approved: 'good', rejected: 'bad', withdrawn: 'neutral' };

export const SEAT_KIND: Labels = { head: 'Head', department: 'Department', role: 'Role', 'ai-agent': 'AI agent' };
export const SEAT_STATUS: Labels = { filled: 'Filled', vacant: 'Open', optional: 'Optional' };

export const PAY_KIND: Labels = { fixed: 'Fixed', variable: 'Variable' };
export const PAY_EVERY: Labels = { month: 'A month', year: 'A year', unit: 'Per unit' };
export const KPI_EVERY: Labels = { month: 'Every month', quarter: 'Every quarter', year: 'Every year' };

export const TENURE: Labels = {
  'under-6-months': 'Under 6 months', '6-to-12-months': '6 to 12 months', '1-to-2-years': '1 to 2 years', '2-to-5-years': '2 to 5 years', 'over-5-years': 'Over 5 years',
};

export const WEEKDAYS: Array<[string, string]> = [['mon', 'Monday'], ['tue', 'Tuesday'], ['wed', 'Wednesday'], ['thu', 'Thursday'], ['fri', 'Friday'], ['sat', 'Saturday'], ['sun', 'Sunday']];
export const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
export const PAY_TIMING: Labels = { 'same-month': 'In the same month', 'next-month': 'In the next month' };

/** The words as the choices of a form or a filter. */
export const picks = (labels: Labels): FormOption[] => Object.entries(labels).map(([value, label]) => ({ value, label }));
