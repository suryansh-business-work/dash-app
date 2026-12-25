/** Sample sessions, the portal's own definition and list answers for the page tests. */
import { sessionAs, type ApiCall } from '@dashapp/platform-ui/testing';
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, vi } from 'vitest';
import type { DocSettingsAnswer, PaperData } from './billing.ts';
import portal from '../../portal.json';

export const definition = portal as PortalDefinition;
export const admin = sessionAs('finance', 'admin', 'priya@acme.com');
export const member = sessionAs('finance', 'member', 'dev@acme.com');
export const FIN = '/api/o/acme/finance';
export const M = (module: string) => `/api/o/acme/m/${module}`;

/** A payment's steps when there is nothing to say about them. */
export const noSteps = { steps: [], stuckSince: null };

/** A module list that answers by the `f.status` filter (the queues), and everything for the log (no filter). */
export function byStatus(lists: Record<string, PortalRecord[]>) {
  return (call: ApiCall) => {
    const status = call.query.get('f.status');
    const items = status === null ? Object.values(lists).flat() : (lists[status] ?? []);
    return { items, total: items.length, page: 1, pageSize: 100 };
  };
}

export const defaults = {
  taxKind: null, priceIncludes: 'both', taxName: 'GST', gstRegistered: false, gstin: null, gstPct: 18, platformFeePct: 5, partnerCommissionPct: 10, partnerCommissionDefault: false, supplierCommissionPct: 10,
  productCommissionPct: 5, channelCutPct: 3, cancellationDeductionPct: 0, minWithdrawalPartner: 1000, minWithdrawalSupplier: 1000,
  minWithdrawalAffiliate: 1000, minWithdrawalContractor: 1000, partnerPayoutMode: 'immediate', supplierPayoutMode: 'immediate',
  payoutDay: 'mon', payoutTime: '18:00', payoutsTo: 'bank', rentalsEnabled: true, rentalCommissionPct: 10, rentalCutoffHours: 2, rentalAutoReleaseDays: 3,
  rentRefundableOnCancel: true, depositRefundable: true, rentalTerms: null, cashInBank: 0, fixedExpensesMonthly: 0, adSpend: 0,
};
export const settingsAnswer = (over: Record<string, unknown> = {}) => ({ settings: { ...defaults, ...over }, id: null });

/** An invoice as its reader sees it. */
export const paper = (over: Partial<PaperData> = {}): PaperData => ({
  heading: 'TAX INVOICE', number: 'INV/2627/0001', status: 'sent', issueDate: '2026-12-01', dueDate: '2026-12-16', reference: 'PO-9', currency: 'INR',
  from: { name: 'Acme Corp', address: '1 MG Road', email: 'pay@acme.com', phone: '', taxLabel: 'GST number', taxNumber: '27AAAAA0000A1Z5' },
  to: { name: 'Kiran', address: '', email: 'kiran@mail.in', phone: '', taxLabel: '', taxNumber: '' },
  lines: [{ description: 'Consulting', unit: 'hour', quantity: 2, unitPrice: 500, discountPct: 10, amount: 900 }, { description: 'Setup', quantity: 1, unitPrice: 100, amount: 100 }],
  inclusive: false, subtotal: 1100, discount: 100, taxes: [{ name: 'GST', pct: 18, taxable: 1000, amount: 180 }], roundOff: 0.4, total: 1180.4, paid: 180, balance: 1000.4,
  payInstructions: 'Pay to the account below', paymentUrl: 'https://pay.example/1', notes: 'Thank you', terms: 'Due in 15 days', footer: 'Acme Corp, Pune', ...over,
});

export const docAnswer: DocSettingsAnswer = {
  settings: {
    businessName: '', address: '', supportEmail: '', supportPhone: '', invoicePrefix: 'INV', yearStartMonth: 4, numberDigits: 4, paymentTermsDays: 15, taxInclusive: false, roundTotal: false,
    taxRates: [{ id: 'r1', name: 'GST 18', pct: 18, parts: [{ name: 'CGST', pct: 9 }, { name: 'SGST', pct: 9 }] }], payInstructions: '', remindersOn: false, reminderDays: [-3, 7], notifyPayees: true, payOnline: false,
    templates: { receipt: { heading: 'RECEIPT', terms: '', footer: '', note: '' } },
  },
  version: 3, kinds: [{ id: 'invoice', label: 'Invoice', heading: 'TAX INVOICE' }, { id: 'receipt', label: 'Payment receipt', heading: 'RECEIPT' }],
  rates: [{ id: 'r1', name: 'GST 18', pct: 18, parts: [] }], business: 'Acme Corp', taxLabel: 'GST number', nextNumber: 'INV/2627/0001', gstStates: [],
};
export const pdfResponse = () => new Response(new Blob(['%PDF-1.4']), { status: 200, headers: { 'content-type': 'application/pdf' } });

/** Waits for a toast that says `text` and closes it (toasts show one at a time). */
export async function toast(text: string) {
  const shown = await screen.findByText(text);
  await userEvent.click(within(shown.closest('.MuiAlert-root') as HTMLElement).getByRole('button', { name: 'Close', hidden: true }));
  await waitFor(() => expect(screen.queryByText(text)).not.toBeInTheDocument());
}

/** jsdom saves no files: a download is a call of `URL.createObjectURL`. */
export function mockDownloads() {
  URL.createObjectURL = vi.fn(() => 'blob:x');
  URL.revokeObjectURL = vi.fn();
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
}
