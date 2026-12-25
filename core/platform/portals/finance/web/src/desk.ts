/** The money desk's API: refunds owed on orders, cancellations, reconciling, the payment gateway, release requests, payees, account checks, figures and who may only read. */
import { dates, request, withQuery, type FileValue, type PortalRecord } from '@dashapp/platform-ui';
import { financeApi, type Point, type ProfitEntry } from './api.ts';
import type { Step } from './billing.ts';

const to = (org: string, ...parts: string[]) => [financeApi(org), ...parts.map(encodeURIComponent)].join('/');
const today = () => `today=${dates.todayKey()}`;
const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });
const put = <T>(path: string, body: unknown) => request<T>(path, { method: 'PUT', body });
type Saved = { record: PortalRecord };

// ---- Refunds owed on orders ----

/** An order cancelled, or goods that came back, whose money is not all back yet. */
export type OwedOrder = {
  key: string; kind: 'cancelled' | 'return'; order: string; number: string; owed: number; customer: string; email: string; items: string; reason: string;
  since: string; days: number; stuck: boolean; paid: number | null; refunded: number | null; asked: Array<{ id: string; reference: string; status: string; amount: number }>;
};
export type OwedOrders = { count: number; owed: number; stuck: number; rows: OwedOrder[] };
export const owedOrdersPath = (org: string) => withQuery(to(org, 'order-refunds'), today());
export const refundOrder = (org: string, key: string, body: { requestId: string; amount: number; note: string }) =>
  post<{ refunds: PortalRecord[]; repeated: boolean }>(to(org, 'order-refunds', key, 'refund'), body);

// ---- Cancellations ----

type Group = { key: string; count: number; total: number };
export type Cancellations = {
  count: number; paid: number; back: number; waiting: number; kept: number; byMonth: Group[]; byReason: Group[];
  rows: Array<{ id: string; from: 'order' | 'refund'; what: string; customer: string | null; reason: string | null; day: string; paid: number; back: number; kept: number; waiting: number }>;
};
export const cancellationsPath = (org: string, from: string, until: string) => withQuery(to(org, 'cancellations'), `from=${from}&to=${until}`);

// ---- One refund, one payment ----

/** How a refund is made up; `known` false when the payment does not say its price, fee and tax. */
export type RefundParts = { paid: number; before: number; cancelled: number; rulePct: number; kept: number; back: number; price: number; fee: number; tax: number; known: boolean };
export type RefundDetail = {
  record: PortalRecord; breakdown: RefundParts | null; payment: PortalRecord | null; others: PortalRecord[]; stuckSince: string | null;
  order: { number: string; status: string; customer: string; items: string; reason: string; total: number; paid: number; refunded: number } | null;
};
export const refundDetailPath = (org: string, id: string) => to(org, 'refunds', id);
export const cancellationPlanPath = (org: string, payment: string, cancelled: number) => withQuery(to(org, 'payments', payment, 'cancellation-plan'), `cancelled=${cancelled}`);
export type CancellationPlan = { left: number; breakdown: RefundParts };
/** One step of a payment: money asked, received, failed or refunded, its invoice and its receipt. `retry` names the way to try it again. */
export type PaymentStep = { step: string; state: 'done' | 'waiting' | 'stuck' | 'failed'; at?: string | null; by?: string | null; why?: string | null; amount?: number | null; retry?: string | null };
export type Progress = { steps: PaymentStep[]; stuckSince: string | null };
/** Tries steps again: those named, or all that can be. One that does not work is in `failed`. */
export const retrySteps = (org: string, id: string, steps: string[]) => post<{ tried: number; failed: Array<{ step: string; why: string }> }>(to(org, 'payments', id, 'retry'), { steps });
export const settlePayment = (org: string, id: string, body: { outcome: string; reference: string; note: string }) => post<Saved>(to(org, 'payments', id, 'settle'), body);

// ---- Rentals ----

/** One rental: the payment it was paid with, the refunds that give its money back, and what happened. */
export type RentalDetail = { record: PortalRecord; payment: PortalRecord | null; refunds: PortalRecord[]; story: Step[]; releasesOn: string | null; terms: string | null };
/** The rental desk: the things for rent with their pieces, what is out and what is late. */
export type DeskThing = { record: PortalRecord; out: number; ahead: number; free: number; short: number };
export type DeskRental = { record: PortalRecord; quantity: number; daysLate: number };
export type RentalDesk = { day: string; things: DeskThing[]; out: DeskRental[]; overdue: DeskRental[] };
export const rentalDeskPath = (org: string) => withQuery(to(org, 'rental-desk'), today());
export const saveThing = (org: string, thing: object) => put<Saved>(to(org, 'rental-items'), thing);
export const rentalPath = (org: string, id: string) => to(org, 'rentals', id);
export const bookRental = (org: string, values: object) => post<PortalRecord>(to(org, 'new', 'rentals'), { values });
export const refundRental = (org: string, id: string) => post<Saved>(to(org, 'rentals', id, 'refund'));
export const payRentalWith = (org: string, id: string, payment: string) => post<Saved>(to(org, 'rentals', id, 'payment'), { payment });
export const addRentalPhotos = (org: string, id: string, body: { files: FileValue[]; note: string }) => post<Saved>(to(org, 'rentals', id, 'photos'), body);
export const emailRentalTerms = (org: string, id: string) => post<{ sent: boolean }>(to(org, 'rentals', id, 'terms'));

// ---- Reconciling ----

export type Difference = {
  key: string; kind: 'payment' | 'refund' | 'waiting' | 'twice' | 'currency' | 'unsettled' | 'settlement'; from: 'shop' | 'client' | 'finance' | 'gateway'; number: string; reported: number | null; recorded: number;
  difference: number | null; payment: string | null; since: string; note: { text: string; by: string; at: string } | null;
};
export type Explained = Difference & { note: NonNullable<Difference['note']> };
export type Reconciled = { open: Difference[]; explained: Explained[]; gap: number; checked: number };
/** The last 12 months, unless `days` says which ones. */
export const reconcilePath = (org: string, days: { from: string; to: string } | null) => withQuery(to(org, 'reconcile'), days ? `from=${days.from}&to=${days.to}` : '');
export const explainDifference = (org: string, key: string, note: string) => post<Reconciled>(to(org, 'reconcile', 'explain'), { key, note });

// ---- The payment gateway ----

export type Sending = 'off' | 'ask' | 'auto';
export type GatewayRules = { refunds: Sending; payouts: Sending; payoutLimit: number; dayLimit: number; bookFees: boolean };
export type Sent = {
  id: string; kind: 'refund' | 'payout' | 'account-check'; module: string; record: string; who: string; amount: number; at: string; by: string; status: string; error: string | null; reference: string | null;
};
/** `keyed`: bank accounts can travel sealed. `heard`: the gateway told of a payment before. `today` is empty for who may not see money. */
export type GatewayPage = {
  settings: GatewayRules; keyed: boolean; heard: boolean; problem: string | null; problemAt: string | null; today: { count: number; total: number } | null; recent: Sent[];
};
export const gatewayPath = (org: string) => to(org, 'gateway');
export const saveGateway = (org: string, body: Partial<GatewayRules>) => put<GatewayPage>(gatewayPath(org), body);

/** Approved money that could go out now; `why` says what keeps it. */
export type ReadyRow = { module: string; id: string; who: string | null; amount: number | null; status: string; dueOn: string | null; why: string | null };
export const readyPath = (org: string) => to(org, 'gateway', 'ready');
export const sendToGateway = (org: string, module: string, ids: string[]) => post<{ sent: number; skipped: Array<{ id: string; why: string }> }>(to(org, 'gateway', 'send'), { module, ids });
export const askGateway = (org: string, module: 'payments' | 'failed-payments', id: string) => post<{ asked: boolean }>(to(org, 'gateway', 'ask'), { module, id });
export const askBank = (org: string, withdrawal: string) => post<{ asked: boolean }>(to(org, 'withdrawals', withdrawal, 'check-with-bank'));

export type Settlement = {
  id: string; provider: string; at: string; currency: string; bankReference: string | null; payments: number; paid: number; fee: number; tax: number; refunds: number; total: number;
};
export const settlementsPath = (org: string) => to(org, 'settlements');

// ---- Failed payments ----

export type Evidence = {
  suggested: string; now: string | null; linked: { id: string; reference: string; status: string } | null;
  same: Array<{ id: string; reference: string | null; total: number; status: string; day: string }>;
};
export const evidencePath = (org: string, id: string) => to(org, 'failed-payments', id, 'evidence');
export const verifyFailed = (org: string, id: string, body: { verification: string; note: string }) => post<Saved>(to(org, 'failed-payments', id, 'verify'), body);

type Fit = 'yes' | 'no' | 'unknown';
/** What the AI read on a customer's proof, beside what the case and the books say. */
export type ProofReading = {
  outcome: 'paid' | 'failed' | 'pending' | 'unclear';
  amount: { said: number | null; currency: string; expected: number; match: Fit };
  date: { said: string | null; expected: string | null; match: Fit };
  reference: { said: string[]; expected: string[]; match: Fit };
  found: { id: string; reference: string; status: string } | null;
  pictures: number;
  unread: Array<{ name: string; why: string }>;
};
export const readProof = (org: string, id: string) => post<ProofReading>(to(org, 'failed-payments', id, 'proof'), {});

// ---- Release requests ----

export type Part = { label: string; amount: number };
export type NewReleaseRow = { payee: string; payeeEmail: string; kind: string; description: string; collected: number | null; gross: number | null; commission: number | null; tax: number | null; amount: number; breakdown: Part[] };
export type NewRelease = { requestId: string; title: string; terms: string; periodStart: string; periodEnd: string; rows: NewReleaseRow[] };
export type ReleasePage = {
  request: string; title: string | null; terms: string | null; periodStart: string | null; periodEnd: string | null; createdAt: string; createdBy: string; waiting: number;
  totals: { asked: number; approved: number; paid: number; toPay: number; inWallet: number }; rows: Array<{ record: PortalRecord; breakdown: Part[] }>;
};
export const releasePath = (org: string, id: string) => to(org, 'releases', id);
export const askReleases = (org: string, body: NewRelease) => post<ReleasePage>(to(org, 'releases'), body);
export const approveReleases = (org: string, id: string, body: { note: string; fundingNote: string }) =>
  post<{ approved: number; left: Array<{ id: string; payee: string; why: string }>; request: ReleasePage }>(to(org, 'releases', id, 'approve'), body);
export const saveProof = (org: string, r: PortalRecord, evidence: FileValue[]) => post<Saved>(to(org, 'payouts', r.id, 'evidence'), { version: r.version, evidence });

// ---- Payees, cycles and bank account checks ----

export type PayeeItem = { module: 'payouts' | 'withdrawals'; id: string; amount: number; status: string; dueOn: string | null; day: string; what: string | null };
export type PayeeAccount = { withdrawal: string; holder: string | null; method: string | null; account: string | null; verified: boolean };
export type Payee = {
  key: string; name: string; email: string; kind: string; asked: number; toPay: number; paid: number; wallet: number; balance: number; items: PayeeItem[]; account: PayeeAccount | null;
  cycle: string; day: string; next: string;
};
export type Payees = { totals: { asked: number; toPay: number; paid: number; wallet: number }; rows: Payee[] };
export const payeesPath = (org: string) => withQuery(to(org, 'payees'), today());
export const saveCycle = (org: string, body: { payee: string; cycle: string; day: string; note: string }) => put<Payees>(to(org, 'payees', 'cycle'), body);

export type BankCheck = {
  id: string; withdrawal: string; payee: string | null; holder: string | null; registeredName: string | null; account: string | null; method: string | null; outcome: string;
  match: number; reference: string | null; note: string | null; by: string; at: string;
};
export type WaitingAccount = PayeeAccount & { payee: string; amount: number; day: string };
/** `byBank`: payouts go through the gateway here, so it can also ask the bank whose account it is. */
export type BankChecks = { waiting: WaitingAccount[]; checks: BankCheck[]; byBank: boolean };
export const bankChecksPath = (org: string) => to(org, 'bank-checks');
export const checkAccount = (org: string, withdrawal: string, body: { outcome: string; registeredName: string; reference: string; note: string }) =>
  post<Saved & { match: number }>(to(org, 'withdrawals', withdrawal, 'check'), body);

// ---- Figures ----

export type MonthRow = { key: string; value: number; before: number; deltaPct: number | null; money: boolean };
export type MonthAnswer = { from: string; to: string; beforeFrom: string; beforeTo: string; rows: MonthRow[] };
export const monthPath = (org: string) => withQuery(to(org, 'month'), today());

export type MetricUnit = 'number' | 'money' | 'pct';
export type OwnFigure = { key: string; label: string; unit: MetricUnit; group: string; meaning: string; formula: string; values: Array<{ month: string; value: number }> };
export type Meanings = { computed: Array<{ key: string; label?: string; meaning: string; formula: string; setting: string | null }>; own: OwnFigure[] };
/** An own figure as the Startup dashboard shows it for its period. */
export type OwnInPeriod = OwnFigure & { metric: { value: number; deltaPct?: number | null; series?: Point[] } | null };
export const metricsPath = (org: string) => to(org, 'metrics');
export const saveFigure = (org: string, body: { key: string; label: string; unit: string; group: string; meaning: string; formula: string; month: string; value: number | null }) =>
  put<Meanings>(metricsPath(org), body);
export const deleteFigure = (org: string, key: string) => request<unknown>(to(org, 'metrics', key), { method: 'DELETE' });

// ---- Reports, alerts, access ----

/** The profit report of these offerings as a PDF file. */
export async function profitPdf(org: string, body: { name: string; entries: ProfitEntry[]; notes: string }): Promise<Blob> {
  const response = await fetch(to(org, 'profit', 'pdf'), {
    method: 'POST', credentials: 'same-origin', headers: { 'content-type': 'application/json', 'x-portal-request': '1' }, body: JSON.stringify(body),
  });
  if (response.ok) return response.blob();
  const said = (await response.json().catch(() => null)) as { error?: string } | null;
  throw new Error(said?.error ?? 'The PDF could not be made. Please try again.');
}
export const mailScenario = (org: string, id: string, body: { to: string; note: string }) => post<{ sent: boolean; to: string }>(to(org, 'profit-scenarios', id, 'email'), body);
/** The channels of the organization's Slack workspace, as Integrations reads them. */
export type SlackChannel = { id: string; name: string; private: boolean; member: boolean };
export const slackChannelsPath = (org: string) => to(org, 'slack', 'channels');
export const testAlert = (org: string, rule: string) => post<{ to: string; channel: string }>(to(org, 'alert-rules', rule, 'test'));

export type Person = { email: string; role: string; readOnly: boolean; by: string | null; at: string | null };
export type Access = { people: Person[]; readOnly: boolean };
export const accessPath = (org: string) => to(org, 'access');
/** Whether the signed-in person may only read. */
export const myAccessPath = (org: string) => to(org, 'access', 'me');
export const saveAccess = (org: string, body: { email: string; readOnly: boolean; note: string }) => put<Access>(accessPath(org), body);
