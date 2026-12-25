/** The company's books: money owed both ways, budgets against spend, invoices that repeat and the accounts payees sent. */
import { dates, request, withQuery, type PortalRecord } from '@dashapp/platform-ui';
import { financeApi } from './api.ts';
import { invoiceBody, type InvoiceDraft, type InvoiceValues, type Line } from './billing.ts';

const to = (org: string, ...parts: string[]) => [financeApi(org), ...parts.map(encodeURIComponent)].join('/');
const today = () => `today=${dates.todayKey()}`;
const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });

type CountAmount = { count: number; amount: number };

/** What came in and went out over whole months. */
export type Company = {
  from: string; to: string; billed: number; received: number; spent: number; profit: number; marginPct: number | null; owedToUs: number; billsToPay: number;
  months: Array<{ month: string; label: string; billed: number; received: number; spent: number; profit: number }>;
  costs: Array<{ key: string; label: string; amount: number; sharePct: number }>;
};
export const companyPath = (org: string, from: string, until: string) => withQuery(to(org, 'company'), `from=${from}&to=${until}`);

/** Open invoices by how late they are. */
export type Age = 'not-due' | 'to-30' | 'to-60' | 'over-60';
export type Receivables = {
  today: string; total: number; late: number; count: number;
  buckets: Array<{ key: Age; count: number; amount: number; sharePct: number }>;
  customers: Array<{ customer: string; owed: number; byAge: number[]; daysLate: number }>;
  invoices: Array<{ id: string; number: string; customer: string; dueDate: string; daysLate: number; age: Age; owed: number; amount: number }>;
};
export const receivablesPath = (org: string) => withQuery(to(org, 'receivables'), today());

export type BudgetRow = { key: string; label: string; budget: number; actual: number; left: number; usedPct: number | null };
export type BudgetReport = { month: string; rows: BudgetRow[]; total: Omit<BudgetRow, 'key' | 'label'> };
export const budgetReportPath = (org: string, month: string) => withQuery(to(org, 'budget-report'), `month=${month}`);

/** Suppliers' bills: the ledger's expenses with a day to pay by. */
export type Bills = { today: string; owed: CountAmount; late: CountAmount; soon: CountAmount; open: PortalRecord[]; paid: PortalRecord[] };
export const billsPath = (org: string) => withQuery(to(org, 'bills'), today());
export const payBill = (org: string, id: string, body: { paidOn: string; undo: boolean }) => post<{ record: PortalRecord }>(to(org, 'bills', id, 'paid'), body);

/** An invoice made again and again; each run leaves a draft. */
export type Plan = {
  id: string; made: number; invoice: Omit<InvoiceDraft, 'items'> & { lines: Array<Omit<Line, 'amount'>> }; every: string; startDate: string; endDate: string; status: 'active' | 'paused' | 'ended';
  next: string; customer: string; error: string; lastDraft: string; lastDay: string; by: string; amount: number;
};
export type PlanValues = { every: string; startDate: string; endDate: string; invoice: InvoiceValues };
export const plansPath = (org: string) => to(org, 'recurring');
export const savePlan = (org: string, id: string | null, { invoice, ...plan }: PlanValues) =>
  post<{ plan: Plan }>(id ? to(org, 'recurring', id) : plansPath(org), { ...plan, invoice: invoiceBody(invoice) });
export const setPlan = (org: string, id: string, status: Plan['status']) => post<{ plan: Plan }>(to(org, 'recurring', id, 'state'), { status });
export const runPlan = (org: string, plan: Plan) => post<{ plan: Plan }>(to(org, 'recurring', plan.id, 'run'), { next: plan.next });

/** An account a payee sent themselves, to check before it is paid to. `match`: how near the bank's name is to theirs. */
export type PayeeAccount = {
  id: string; email: string; holder: string; method: string; ifsc: string; upi: string; number: string; status: string; at: string;
  registeredName: string; reference: string; note: string; checkedBy: string; checkedAt: string; match: number;
};
export type PayeeAccounts = { waiting: number; accounts: PayeeAccount[] };
export const payeeAccountsPath = (org: string) => to(org, 'payee-accounts');
export const checkPayeeAccount = (org: string, id: string, body: { outcome: string; registeredName: string; reference: string; note: string }) =>
  post<{ account: PayeeAccount }>(to(org, 'payee-accounts', id, 'check'), body);
export const payeeAccountNumber = async (org: string, id: string) => (await post<{ accountNumber: string }>(to(org, 'payee-accounts', id, 'number'))).accountNumber;

/** What one unit of a currency is worth in the organization's own (`own`), from a day on. */
export type Rate = { currency: string; day: string; rate: number; by: string };
export type Rates = { own: string; rates: Rate[] };
export const ratesPath = (org: string) => to(org, 'rates');
/** Without a `rate` the one of that day is deleted. */
export const saveRate = (org: string, body: { currency: string; day: string; rate: number | null }) => request<Rates>(ratesPath(org), { method: 'PUT', body });
