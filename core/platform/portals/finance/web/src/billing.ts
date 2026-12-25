/** Invoices, invoice settings, refunds, the payment search and the change history: their API and its shapes. Every total comes from the server. */
import { ApiError, downloadBlob, request, withQuery, type PortalRecord } from '@dashapp/platform-ui';
import { financeApi } from './api.ts';
import type { Progress } from './desk.ts';

export type TaxRate = { id: string; name: string; pct: number; parts: Array<{ name: string; pct: number }> };
export type Line = { description: string; unit?: string; quantity: number; unitPrice: number; discountPct?: number; tax?: string; taxName?: string; taxPct?: number; hsn?: string; amount: number };
export type TaxLine = { name: string; pct: number; taxable: number; amount: number };
export type Totals = { subtotal: number; discount: number; tax: number; roundOff: number; total: number; taxes: TaxLine[] };
type Party = { name: string; address: string; email: string; phone: string; taxLabel: string; taxNumber: string };
/** A document as its reader sees it: an invoice, a receipt or a payment statement. */
export type PaperData = {
  heading: string; number: string; status: string; issueDate: string; dueDate: string; reference: string; currency: string;
  from: Party; to: Party; lines: Line[]; inclusive: boolean; subtotal: number; discount: number; taxes: TaxLine[]; roundOff: number;
  total: number; paid: number; balance: number; payInstructions: string; paymentUrl: string; notes: string; terms: string; footer: string;
  /** The state of the supply, for an organization with a GST number. */
  placeOfSupply?: string;
};

export type Template = { heading: string; terms: string; footer: string; note: string };
export type DocSettings = {
  businessName: string; address: string; supportEmail: string; supportPhone: string; invoicePrefix: string; yearStartMonth: number; numberDigits: number;
  paymentTermsDays: number; taxInclusive: boolean; roundTotal: boolean; taxRates: TaxRate[]; payInstructions: string; remindersOn: boolean;
  reminderDays: number[]; notifyPayees: boolean; payOnline: boolean; templates: Record<string, Template>;
};
export type DocSettingsAnswer = {
  settings: DocSettings; version: number; kinds: Array<{ id: string; label: string; heading: string }>; rates: TaxRate[]; business: string; taxLabel: string; nextNumber: string;
  /** The states a supply can be made in; empty without a GST number. */
  gstStates: Array<{ code: string; name: string }>;
};

export type LineDraft = { description: string; unit: string; quantity: string; unitPrice: string; discountPct: string; tax: string; hsn: string };
export type InvoiceDraft = {
  customer: string; customerEmail: string; customerPhone: string; billingAddress: string; customerTaxId: string; reference: string; items: LineDraft[];
  taxInclusive: boolean; issueDate: string; dueDate: string; paymentUrl: string; terms: string; notes: string; placeOfSupply: string;
};
export type InvoiceDetail = {
  record: PortalRecord;
  paper: PaperData;
  payments: Array<{ payment: string; amount: number; by: string; at: string; reference: string | null; method: string | null; paidAt: string | null; bankReference: string | null }>;
  messages: Array<{ id: string; event: string; to: string; subject: string; status: string; error: string | null; at: string }>;
  links: Array<{ id: string; status: string; createdAt: string; expiresAt?: string | null }>;
};
export type OpenPayment = { id: string; reference: string; customer: string | null; paidAt: string; method: string | null; total: number; free: number; sameCustomer: boolean };

const root = (org: string) => `${financeApi(org)}/invoices`;
export const invoicePath = (org: string, id: string, rest = '') => `${root(org)}/${encodeURIComponent(id)}${rest}`;
export const docSettingsPath = (org: string) => `${financeApi(org)}/doc-settings`;
export const paymentPath = (org: string, id: string, rest = '') => `${financeApi(org)}/payments/${encodeURIComponent(id)}${rest}`;

const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });
type Saved = { record: PortalRecord };

type AnyLine = { quantity: string | number; unitPrice: string | number; discountPct: string | number };
/** A draft as it is typed or as it was checked. */
export type InvoiceValues = Omit<InvoiceDraft, 'items'> & { items: ReadonlyArray<Omit<LineDraft, keyof AnyLine> & AnyLine> };
/** The draft as the server takes it: typed numbers as numbers. */
export const invoiceBody = ({ items, ...d }: InvoiceValues) => ({
  ...d,
  lines: items.map((l) => ({ ...l, quantity: Number(l.quantity), unitPrice: Number(l.unitPrice), discountPct: Number(l.discountPct) })),
});
export const priceInvoice = (org: string, d: InvoiceValues) => post<Totals>(`${root(org)}/preview`, invoiceBody(d));
export const createInvoice = (org: string, d: InvoiceValues) => post<Saved>(root(org), invoiceBody(d));
export const updateInvoice = (org: string, id: string, version: number, d: InvoiceValues) =>
  request<Saved>(invoicePath(org, id), { method: 'PUT', body: { version, invoice: invoiceBody(d) } });
export const issueInvoice = (org: string, id: string, body: { issueDate: string; send: boolean; message: string }) => post<Saved>(invoicePath(org, id, '/issue'), body);
export const sendInvoice = (org: string, id: string, body: { to: string; message: string }) => post<Saved>(invoicePath(org, id, '/send'), body);
export const remindInvoice = (org: string, id: string) => post<Saved>(invoicePath(org, id, '/remind'));
export const cancelInvoice = (org: string, id: string, reason: string) => post<Saved>(invoicePath(org, id, '/cancel'), { reason });
export const copyInvoice = (org: string, id: string) => post<Saved>(invoicePath(org, id, '/copy'));
export const linkInvoice = (org: string, id: string) => post<{ link: { url: string } }>(invoicePath(org, id, '/links'));
export const closeLink = (org: string, id: string, link: string) => request<unknown>(invoicePath(org, id, `/links/${encodeURIComponent(link)}`), { method: 'DELETE' });
export const takePayment = (org: string, id: string, body: { requestId: string; amount: number; method: string; paidOn: string; reference: string; receipt: boolean }) =>
  post<Saved>(invoicePath(org, id, '/payments'), body);
export const matchPayment = (org: string, id: string, payment: string, amount: number) => post<Saved>(invoicePath(org, id, '/matches'), { payment, amount });
export const unmatchPayment = (org: string, id: string, payment: string) => request<Saved>(invoicePath(org, id, `/matches/${encodeURIComponent(payment)}`), { method: 'DELETE' });

export const saveDocSettings = (org: string, settings: DocSettings, version: number) =>
  request<DocSettingsAnswer>(docSettingsPath(org), { method: 'PUT', body: { settings, version } });
export const previewDocument = (org: string, kind: string, settings: DocSettings) => post<{ paper: PaperData }>(`${docSettingsPath(org)}/preview`, { kind, settings });

type CountTotal = { count: number; total: number };
export type PaymentTotals = { received: CountTotal; refunded: CountTotal; net: number; pending: CountTotal; failed: CountTotal };
export type PaymentFilter = { q: string; status: string; method: string; from: string; to: string };
export type Step = { at: string; kind: string; what: string; by: string; amount: number | null };
export type PaymentDetailData = {
  record: PortalRecord; free: number; invoices: Array<{ id: string; number: string; amount: number; status: string }>; refunds: PortalRecord[]; cases: PortalRecord[]; story: Step[]; progress: Progress;
  /** The shop order it paid for, when there is one. */
  order?: { number: string; status: string; items: string; coupon: string; discount: number; total: number; customer: string; email: string; phone: string } | null;
  /** When the gateway was asked about it, and what it said. */
  asked: Array<{ at: string; by: string; said: string }>;
};
/** `path?a=1` with only the words that are filled. */
export const queryPath = (path: string, words: Record<string, string>) =>
  withQuery(path, new URLSearchParams(Object.entries(words).filter(([, v]) => v !== '')).toString());
export const sendReceipt = (org: string, id: string) => post<unknown>(paymentPath(org, id, '/receipt'));
export const stepRefund = (org: string, id: string, body: { outcome: string; reference: string; note: string }) =>
  post<Saved>(`${financeApi(org)}/refunds/${encodeURIComponent(id)}/step`, body);

export type TraceAnswer = {
  payments: PaymentDetailData[]; more: number;
  others: Array<{ module: string; id: string; title: string | null; status: string | null; amount: number | null; day: string; reference: string | null }>;
};
export type Change = { label: string; hidden?: boolean; money?: boolean; from?: unknown; to?: unknown };
export type HistoryLine = { id: string; module: string; moduleName: string; record: string; title: string; action: string; by: string; at: string; changes: Change[] };

/** A new id for one money request: sent again after a lost answer, the server saves it once. */
export const newRequestId = (): string => crypto.randomUUID();

/** Downloads a PDF the server makes; its refusal (letters the PDF cannot show) is thrown with the server's words. */
export async function downloadPdf(path: string, name: string): Promise<void> {
  const response = await fetch(path, { credentials: 'same-origin' });
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null;
    throw new ApiError(response.status, body?.error ?? 'The PDF could not be made. Please try again.');
  }
  downloadBlob(await response.blob(), name);
}
