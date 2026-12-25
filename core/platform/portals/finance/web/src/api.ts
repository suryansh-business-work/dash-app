/** The Finance portal's own API (`/api/o/:org/finance/...`), the module lists its pages read, and the shapes they answer with. */
import { dates, listQuery, moduleApi, orgApi, recordApi, request, withQuery, type PortalRecord, type RecordPage } from '@dashapp/platform-ui';
import type { OwnInPeriod } from './desk.ts';

export const financeApi = (org: string) => `${orgApi(org)}/finance`;
const one = (org: string, path: string, id: string, action: string) => `${financeApi(org)}/${path}/${encodeURIComponent(id)}/${action}`;

/** Up to 100 records of `module` with `filters` (e.g. `{ status: 'pending' }`), newest first unless `sort` says otherwise. */
export const listPath = (org: string, module: string, filters: Record<string, string> = {}, sort = 'createdAt') =>
  withQuery(moduleApi(org, module), listQuery({ filters, sort: { field: sort, dir: 'desc' }, pageSize: 100 }));
export type { RecordPage };

export type Settings = Record<string, unknown>;
export type SettingsAnswer = { settings: Settings; id: string | null };
export const settingsPath = (org: string) => `${financeApi(org)}/settings`;
export const saveSettings = (org: string, body: Settings) => request<SettingsAnswer>(settingsPath(org), { method: 'PUT', body });

export type Point = { label: string; value: number };
export type Metric = { value: number; deltaPct?: number; series?: Point[] };
export type Startup = {
  from: string;
  to: string;
  metrics: Record<string, Metric>;
  settings: { cashInBank: number; fixedExpensesMonthly: number; adSpend: number };
  /** The figures the organization enters itself, for this period. */
  own: OwnInPeriod[];
  /** Counted from what other portals tell, since the day counting began. */
  told: Array<{ key: string; label: string; metric: Metric; since: string }>;
};
export const startupPath = (org: string, from: string, to: string) => `${financeApi(org)}/startup?from=${from}&to=${to}`;

/** `used`: how many expenses hold the option. */
export type Option = { kind: string; key: string; label: string; active: boolean; sortOrder: number; id: string | null; builtIn: boolean; used?: number };
export type Options = Record<string, Option[]>;
export const optionsPath = (org: string) => `${financeApi(org)}/expense-options`;

export type Breakdown = { key: string; total: number; count: number };
export type LedgerDashboard = {
  summary: { count: number; gross: number; refunds: number; net: number; byCategory: Array<{ key: string; total: number }> };
  dashboard: {
    count: number;
    total: number;
    byStatus: Record<string, { count: number; total: number }>;
    totalCompensation: number;
    pendingCompensation: number;
    currentMonth: number;
    previousMonth: number;
    byCategory: Breakdown[];
    byRelatedType: Breakdown[];
    byRelatedTo: Breakdown[];
    byPerson: Breakdown[];
    byCompensationMethod: Breakdown[];
  };
};
const withWords = (path: string, words: Record<string, string>) => withQuery(path, new URLSearchParams(Object.entries(words).filter(([, v]) => v !== '')).toString());

/** What the ledger and its dashboard can be narrowed to; an empty word does not filter. */
export type LedgerFilter = { category: string; paymentMethod: string; status: string; relatedType: string; relatedTo: string; paidBy: string; costCentre: string; missingBill: string; from: string; to: string };
export type LedgerPage = { items: PortalRecord[]; total: number; page: number; pageSize: number; sums: { amount: number; refunded: number; net: number; pending: number } };
/** The names the ledger already uses, most used first. */
export type LedgerNames = { related: Array<{ type: string; name: string; count: number; net: number }>; vendors: string[]; people: string[] };
export const ledgerPath = (org: string, words: Record<string, string>) => withWords(`${financeApi(org)}/ledger`, words);
export const ledgerNamesPath = (org: string) => `${financeApi(org)}/ledger/names`;
/** A record of another portal an expense can be linked to, with what was spent on it so far. */
export type LedgerRecord = { record: string; name: string; detail: string; count: number; net: number };
export const ledgerRecordsPath = (org: string, words: { relatedType?: string; q?: string; record?: string }) => withWords(`${financeApi(org)}/ledger/records`, words);
export const ledgerDashboardPath = (org: string, filter: LedgerFilter) => withWords(`${financeApi(org)}/ledger/dashboard`, { ...filter, today: dates.todayKey() });
export const deleteLedger = (org: string, r: PortalRecord) => request<unknown>(`${financeApi(org)}/ledger/${encodeURIComponent(r.id)}?version=${r.version}`, { method: 'DELETE' });

type CountTotal = { count: number; total: number };
export type ClaimTotals = { submitted: CountTotal; approved: CountTotal; paidThisMonth: CountTotal; rejected: CountTotal };
export const claimTotalsPath = (org: string) => `${financeApi(org)}/expenses/summary?today=${dates.todayKey()}`;

/** Approved releases and withdrawals nobody paid yet, by the day they are to be paid. */
export type Due = {
  today: CountTotal; later: CountTotal;
  rows: Array<{ module: 'payouts' | 'withdrawals'; id: string; payee: string | null; kind: string | null; amount: number | null; dueOn: string; late: boolean; due: boolean }>;
};
export const duePath = (org: string) => `${financeApi(org)}/due?today=${dates.todayKey()}`;

/** A salary of a payroll run; `pay` (the amounts) comes only to owners and admins. */
export type Salary = PortalRecord & { pay?: { gross: number; deductions: number; net: number; employer: number } };
export type SalaryStatus = 'waiting' | 'processing' | 'paid' | 'failed' | 'held';
export type PayrollPage = { run: PortalRecord; salaries: Salary[]; totals: Record<SalaryStatus, { count: number; net: number | null }>; money: boolean };
export type SalaryOutcome = 'processing' | 'paid' | 'failed' | 'hold' | 'release';
export type SalaryAnswer = { done: number; skipped: Array<{ id: string; employee: string; why: string }>; completed: boolean };
export const payrollPath = (org: string, id: string) => `${financeApi(org)}/payroll/${encodeURIComponent(id)}`;
export const stepSalaries = (org: string, run: string, body: { ids: string[]; outcome: SalaryOutcome; reference: string; note: string }) =>
  request<SalaryAnswer>(one(org, 'payroll', run, 'salaries'), { method: 'POST', body });
export const payRun = (org: string, run: string, reference: string) => request<Saved>(one(org, 'payroll', run, 'paid'), { method: 'POST', body: { reference } });

export type LedgerRefund = { id: string; date: string; amount: number; note: string; at: string };
type Saved = { record: PortalRecord };
export const createLedger = (org: string, body: object) => request<Saved>(`${financeApi(org)}/ledger`, { method: 'POST', body });
export const updateLedger = (org: string, id: string, body: object) => request<Saved>(`${financeApi(org)}/ledger/${encodeURIComponent(id)}`, { method: 'PUT', body });
export const addLedgerRefund = (org: string, id: string, body: object) => request<Saved>(one(org, 'ledger', id, 'refunds'), { method: 'POST', body });
export const removeLedgerRefund = (org: string, id: string, refund: string) =>
  request<Saved>(`${one(org, 'ledger', id, 'refunds')}/${encodeURIComponent(refund)}`, { method: 'DELETE' });

export const reviewExpense = (org: string, id: string, body: object) => request<Saved>(one(org, 'expenses', id, 'review'), { method: 'POST', body });
export const payExpense = (org: string, id: string, body: object) => request<Saved>(one(org, 'expenses', id, 'paid'), { method: 'POST', body });
export const refundPayment = (org: string, id: string, body: object) =>
  request<{ payment: PortalRecord; refund: PortalRecord }>(one(org, 'payments', id, 'refund'), { method: 'POST', body });
export const reviewFailed = (org: string, id: string, body: object) => request<Saved>(one(org, 'failed-payments', id, 'review'), { method: 'POST', body });
export const refundFailed = (org: string, id: string, body: object) => request<Saved>(one(org, 'failed-payments', id, 'refund'), { method: 'POST', body });
export const reviewRelease = (org: string, id: string, body: object) => request<Saved>(one(org, 'payouts', id, 'review'), { method: 'POST', body });
export const payRelease = (org: string, id: string, body: object) => request<Saved>(one(org, 'payouts', id, 'paid'), { method: 'POST', body });
export const decideWithdrawal = (org: string, id: string, body: object) => request<Saved>(one(org, 'withdrawals', id, 'decide'), { method: 'POST', body });
export const settleWithdrawal = (org: string, id: string, body: object) => request<Saved>(one(org, 'withdrawals', id, 'settle'), { method: 'POST', body });
/** The full account number of a withdrawal or transfer (owners and admins; every look is recorded). */
export const accountNumber = async (org: string, module: 'withdrawals' | 'transfers', id: string) =>
  (await request<{ accountNumber: string }>(one(org, module, id, 'account'), { method: 'POST' })).accountNumber;
export const sendMoney = (org: string, body: object) => request<Saved & { repeated: boolean }>(`${financeApi(org)}/transfers`, { method: 'POST', body });
export const settleTransfer = (org: string, id: string, body: object) => request<Saved>(one(org, 'transfers', id, 'settle'), { method: 'POST', body });
export const releasePayroll = (org: string, id: string, body: object) => request<Saved>(one(org, 'payroll', id, 'release'), { method: 'POST', body });
export const returnPayroll = (org: string, id: string, body: object) => request<Saved>(one(org, 'payroll', id, 'return'), { method: 'POST', body });
export const closeRental = (org: string, id: string, body: object) => request<Saved>(one(org, 'rentals', id, 'close'), { method: 'POST', body });

export type Account = { id: string; payee: string | null; payeeEmail: string | null; method: string; holder: string; account: string; ifsc: string };
export const accountsPath = (org: string) => `${financeApi(org)}/accounts`;

export type RoundOffs = { count: number; total: number; rows: Array<{ id: string; day: string; reference: string | null; customer: string | null; total: number; roundOff: number; status: string; method: string }> };
export const roundOffsPath = (org: string, words: Record<string, string>) => withWords(`${financeApi(org)}/round-offs`, words);

export type ProfitEntry = {
  label: string;
  unitPrice: number;
  priceIncludes: 'both' | 'tax' | 'commission' | 'none';
  units: number;
  freeUnits: number;
  batches: number;
  taxPct: number;
  platformFeePct: number;
  channelCutPct: number;
  supplierAmount: number;
  supplierCommissionPct: number;
  partnerCommissionPct: number;
  expenses: Array<{ key: string; label: string; amount: number; borneBy: 'business' | 'partner' | 'supplier' }>;
};
export type ProfitResult = {
  totalUnits: number;
  payableUnits: number;
  collectionTotal: number;
  taxAmount: number;
  netAmount: number;
  platformFeeAmount: number;
  channelCutAmount: number;
  supplierReceives: number;
  partnerReceives: number;
  businessRevenue: number;
  expenseTotal: number;
  supplierNet: number;
  partnerNet: number;
  businessNet: number;
  partnerNetPercent: number;
  scaled: { batches: number; collectionTotal: number; businessNet: number; partnerNet: number; supplierNet: number; expenseTotal: number };
};
export type ProfitTotals = { batches: number; collectionTotal: number; businessNet: number; partnerNet: number; supplierNet: number; expenseTotal: number };
export const calculateProfit = (org: string, entries: ProfitEntry[]) =>
  request<{ results: ProfitResult[]; totals: ProfitTotals }>(`${financeApi(org)}/profit/calculate`, { method: 'POST', body: { entries } });
export const saveScenario = (org: string, body: { name: string; entries: ProfitEntry[]; notes: string }) =>
  request<Saved & { totals: ProfitTotals }>(`${financeApi(org)}/profit-scenarios`, { method: 'POST', body });
/** Saves over the scenario the figures were opened from. */
export const updateScenario = (org: string, r: PortalRecord, body: { name: string; entries: ProfitEntry[]; notes: string }) =>
  request<Saved & { totals: ProfitTotals }>(`${financeApi(org)}/profit-scenarios/${encodeURIComponent(r.id)}`, { method: 'PUT', body: { ...body, version: r.version } });
export const deleteRecord = (org: string, module: string, id: string, version: number) => request<unknown>(`${recordApi(org, module, id)}?version=${version}`, { method: 'DELETE' });

export const createRecord = (org: string, module: string, values: object) => request<PortalRecord>(moduleApi(org, module), { method: 'POST', body: { values } });
export const updateRecord = (org: string, module: string, record: PortalRecord, values: object) =>
  request<PortalRecord>(recordApi(org, module, record.id), { method: 'PUT', body: { values: { ...record.values, ...values }, version: record.version } });

export { jsonList } from '@dashapp/platform-ui/json';

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
