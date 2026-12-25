import { formatDateTime, formatMoney } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { admin, definition, FIN, M, member, mockDownloads, pdfResponse, toast, noSteps } from './fixtures.ts';
import { Payments, wordsOf } from './Payments.tsx';
import { leftToRefund } from './RefundDialog.tsx';

const paid = record({ reference: 'PAY-1', customer: 'Kiran', customerEmail: 'kiran@mail.in', total: 1180, refundedAmount: 180, status: 'partially-refunded', paidAt: '2026-12-02T10:00:00Z', method: 'upi' }, { id: 'p1' });
const totals = { received: { count: 2, total: 2180 }, refunded: { count: 1, total: 180 }, net: 2000, pending: { count: 1, total: 50 }, failed: { count: 0, total: 0 } };
const detail = (over: object = {}) => ({
  record: paid, free: 400, invoices: [{ id: 'i1', number: 'INV/2627/0001', amount: 600, status: 'paid' }], cases: [], asked: [],
  refunds: [record({ reference: 'REF-1', amount: 180, reason: 'Late', status: 'refunded' }, { id: 'r1' })],
  story: [{ at: '2026-12-02T10:00:00Z', kind: 'paid', what: 'Paid by UPI', by: '', amount: 1180 }, { at: '2026-12-03T10:00:00Z', kind: 'email', what: 'Receipt sent', by: 'priya@acme.com', amount: null }], progress: noSteps, ...over,
});
const list = { items: [paid], total: 1, page: 1, pageSize: 25 };
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${FIN}/payments/summary`]: totals, [`GET ${M('payments')}`]: list, [`GET ${FIN}/payments/p1`]: detail(), [`GET /api/o/acme/views/finance.payments`]: { items: [] }, ...over,
});
const page = (session = admin, path = '/o/acme') => renderPage(<Payments title="Payment logs" />, { session, definition, path });
const open = async () => {
  await userEvent.click(await screen.findByText('PAY-1'));
  return screen.findByRole('dialog', { name: 'PAY-1' });
};

beforeEach(mockDownloads);

describe('Payments', () => {
  it('knows what is left to refund and reads the table filters', () => {
    expect(leftToRefund(paid)).toBe(1000);
    expect(leftToRefund(record({}, { id: 'p0' }))).toBe(0);
    const q = { search: 'kiran', page: 1, pageSize: 25, sort: null, filters: [{ field: 'status', op: 'in' as const, values: ['success'] }, { field: 'method', op: 'eq' as const, value: 'upi' }] };
    expect(wordsOf(q)).toEqual({ q: 'kiran', status: 'success', method: 'upi' });
    expect(wordsOf({ ...q, filters: [{ field: 'status', op: 'in' }] }).status).toBe('');
  });

  it('adds up the period, and downloads the list as a PDF', async () => {
    const api = mockApi(routes({ [`GET ${FIN}/payments/pdf`]: pdfResponse }));
    page();
    expect(await screen.findByText('₹2,180.00')).toBeInTheDocument();
    expect(screen.getByText('2 payments')).toBeInTheDocument();
    const from = screen.getByLabelText('From');
    await userEvent.clear(from);
    await userEvent.type(from, '2026-11-01');
    await waitFor(() => expect(api.to(`GET ${FIN}/payments/summary`).at(-1)?.query.get('from')).toBe('2026-11-01'));
    await userEvent.click(screen.getByRole('button', { name: 'Download PDF' }));
    await waitFor(() => expect(URL.createObjectURL).toHaveBeenCalled());
    api.set(`GET ${FIN}/payments/pdf`, { status: 422, body: { error: 'Too many payments for one PDF.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Download PDF' }));
    expect(await screen.findByText('Too many payments for one PDF.')).toBeInTheDocument();
  });

  it('shows the whole payment and refunds no more than is left, with a reason and its own id', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/payments/p1/refund`]: { payment: paid, refund: paid } }));
    page();
    const drawer = await open();
    expect(await within(drawer).findByText('INV/2627/0001')).toBeInTheDocument();
    expect(within(drawer).getByText('REF-1 · ₹180.00')).toBeInTheDocument();
    expect(within(drawer).getByText('Paid by UPI · ₹1,180.00')).toBeInTheDocument();
    expect(within(drawer).getByText('Receipt sent')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Refund' }));
    const dialog = await screen.findByRole('dialog', { name: 'Refund PAY-1' });
    const amount = within(dialog).getByLabelText('Amount');
    expect(amount).toHaveValue('1000');
    await userEvent.clear(amount);
    await userEvent.type(amount, '1200');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Refund' }));
    expect(await within(dialog).findByText('At most 1000.00 is left to refund.')).toBeInTheDocument();
    expect(within(dialog).getByText('Say why this is refunded.')).toBeInTheDocument();
    await userEvent.clear(amount);
    await userEvent.type(amount, '200');
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Late delivery');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Refund' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Refund PAY-1' })).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/payments/p1/refund`)[0]?.body).toEqual({ amount: 200, note: 'Late delivery', mode: 'to-source', kind: 'order', requestId: expect.stringMatching(/.{20,}/) as string });
    await waitFor(() => expect(api.to(`GET ${FIN}/payments/summary`).length).toBeGreaterThan(1));
  });

  it('shows the order a shop payment is for, with ways to reach the customer', async () => {
    const order = { number: 'ORD-7', status: 'paid', items: '2 x Mug', coupon: 'DIWALI', discount: 100, total: 1180, customer: 'Kiran', email: 'kiran@mail.in', phone: '+919800000000' };
    mockApi({ ...routes(), [`GET ${FIN}/payments/p1`]: detail({ order }) });
    page();
    await userEvent.click(await screen.findByText('PAY-1'));
    expect(await screen.findByText('Order ORD-7')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'kiran@mail.in' })).toHaveAttribute('href', 'mailto:kiran@mail.in');
    expect(screen.getByRole('link', { name: '+919800000000' })).toHaveAttribute('href', 'tel:+919800000000');
  });

  it('shows an order without a coupon or a phone', async () => {
    const order = { number: 'ORD-8', status: 'paid', items: 'Mug', coupon: '', discount: 0, total: 590, customer: 'Kiran', email: '', phone: '' };
    mockApi({ ...routes(), [`GET ${FIN}/payments/p1`]: detail({ order }) });
    page();
    await userEvent.click(await screen.findByText('PAY-1'));
    expect(await screen.findByText('Order ORD-8')).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
  });

  it('works out what goes back for a cancellation', async () => {
    const plan = (back: number) => ({ left: 1000, breakdown: { ...{ paid: 1180, before: 0, cancelled: 500, rulePct: 10, kept: 50, back: 450, price: 380, fee: 20, tax: 50, known: true }, back } });
    const api = mockApi(routes({
      [`GET ${FIN}/payments/p1/cancellation-plan`]: (call: { query: URLSearchParams }) => plan(Number(call.query.get('cancelled')) * 0.9), [`POST ${FIN}/payments/p1/refund`]: { payment: paid, refund: paid },
    }));
    page();
    await userEvent.click(await within(await open()).findByRole('button', { name: 'Refund' }));
    const dialog = await screen.findByRole('dialog', { name: 'Refund PAY-1' });
    await userEvent.click(within(dialog).getByLabelText('For'));
    await userEvent.click(await screen.findByRole('option', { name: 'A cancellation' }));
    expect(await within(dialog).findByText('Kept by the rule (10%)')).toBeInTheDocument();
    const worth = within(dialog).getByLabelText('Worth of what is cancelled');
    await userEvent.clear(worth);
    await waitFor(() => expect(within(dialog).getByLabelText('Amount')).toHaveValue('0'));
    await userEvent.type(worth, '500');
    await waitFor(() => expect(within(dialog).getByLabelText('Amount')).toHaveValue('450'));
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Cancelled');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Refund' }));
    await waitFor(() => expect(api.to(`POST ${FIN}/payments/p1/refund`)[0]?.body).toMatchObject({ amount: 450, cancelled: 500, kind: 'cancellation' }));
  }, 20_000);

  it('asks the gateway about a payment and shows what it said and kept', async () => {
    const ask = `POST ${FIN}/gateway/ask`;
    const values = { reference: 'PAY-1', total: 10, status: 'failed', gatewayPaymentId: 'pay_1', gatewayFee: 2.4, gatewayTax: 0.4, settlementId: 'setl_1', settledAt: '2026-12-04T10:00:00Z' };
    const asked = [{ at: '2026-12-02T10:00:00Z', by: 'priya@acme.com', said: 'no answer yet' }, { at: '2026-12-01T10:00:00Z', by: 'finance@events', said: 'failed' }];
    const api = mockApi(routes({ [`GET ${FIN}/payments/p1`]: detail({ record: record(values, { id: 'p1' }), asked }), [ask]: { asked: true } }));
    page();
    const drawer = await open();
    expect(await within(drawer).findByText('It says: no answer yet')).toBeInTheDocument();
    expect(within(drawer).getByText(`${formatDateTime('2026-12-02T10:00:00Z')} · priya@acme.com`)).toBeInTheDocument();
    expect(within(drawer).getByText(formatDateTime('2026-12-01T10:00:00Z'))).toBeInTheDocument();
    expect(within(drawer).getByText(`setl_1, ${formatDateTime('2026-12-04T10:00:00Z')}`)).toBeInTheDocument();
    expect(within(drawer).getByText(formatMoney(2.4))).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Receipt PDF' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Ask the gateway' }));
    await toast('The gateway is asked. Its answer shows here by itself.');
    expect(api.to(ask)[0]?.body).toEqual({ module: 'payments', id: 'p1' });
  });

  it('tries failed steps again, one or all', async () => {
    const RETRY = `POST ${FIN}/payments/p1/retry`;
    const steps = [{ step: 'received', state: 'done' }, { step: 'receipt', state: 'failed', why: 'Mailbox full', retry: 'receipt' }, { step: 'refund', state: 'failed', why: 'Balance too low', amount: 300, retry: 'refund:r1' }];
    const progress = { steps, stuckSince: null };
    const api = mockApi(routes({ [`GET ${FIN}/payments/p1`]: detail({ progress }), [RETRY]: { tried: 1, failed: [] } }));
    const first = page();
    const drawer = await open();
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Try again: Receipt sent' }));
    await toast('Tried again. The result shows here when it comes.');
    expect(api.to(RETRY)[0]?.body).toEqual({ steps: ['receipt'] });
    expect(api.to(`GET ${FIN}/payments/p1`).length).toBeGreaterThan(1);
    api.set(RETRY, { tried: 1, failed: [{ step: 'refund:r1', why: 'Refunds through the gateway are switched off.' }] });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Try all again' }));
    await toast('Not everything worked: Refunds through the gateway are switched off.');
    expect(api.to(RETRY)[1]?.body).toEqual({ steps: [] });
    api.set(RETRY, { status: 422, body: { error: 'There is nothing left to try again here.' } });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Try again: Refund not sent' }));
    await toast('There is nothing left to try again here.');
    first.unmount();
    // Only an owner or admin tries again.
    page(member);
    expect(await within(await open()).findByText('Refund not sent · ₹300.00')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Try/ })).not.toBeInTheDocument();
  });

  it('shows the steps of a stuck payment and records what happened to it', async () => {
    const settle = `POST ${FIN}/payments/p1/settle`;
    const steps = [{ step: 'made', state: 'done', at: '2026-12-01T10:00:00Z', by: 'shop', amount: 1180 }, { step: 'received', state: 'stuck', why: 'No answer' }, { step: 'checked', state: 'waiting' }];
    const waiting = record({ reference: 'PAY-1', total: 10, status: 'pending' }, { id: 'p1' });
    const api = mockApi(routes({
      [`GET ${FIN}/payments/p1`]: detail({ record: waiting, progress: { steps, stuckSince: '2026-12-01T10:00:00Z' } }), [settle]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { reference: 'This reference is on another payment.' } } },
    }));
    page();
    const drawer = await open();
    expect(await within(drawer).findByText(/^Stuck: no answer about this payment since/)).toBeInTheDocument();
    const list = within(drawer).getByRole('list', { name: 'Steps of the payment' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(3);
    expect(within(list).getByText('Payment asked for · ₹1,180.00')).toBeInTheDocument();
    expect(within(list).getByText('checked')).toBeInTheDocument();
    const start = async () => {
      await userEvent.click(within(drawer).getByRole('button', { name: 'Record what happened' }));
      return screen.findByRole('dialog', { name: 'What happened to PAY-1' });
    };
    const closed = () => waitFor(() => expect(screen.queryByRole('dialog', { name: 'What happened to PAY-1' })).not.toBeInTheDocument());
    await userEvent.click(within(await start()).getByRole('button', { name: 'Cancel' }));
    await closed();
    const dialog = await start();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    expect(await within(dialog).findByText('Say where you looked.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Bank reference'), 'BANK-1');
    await userEvent.type(within(dialog).getByLabelText('Where you looked'), 'The bank app');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    expect(await within(dialog).findByText('This reference is on another payment.')).toBeInTheDocument();
    api.set(settle, { record: waiting });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await closed();
    expect(api.to(settle)[1]?.body).toEqual({ outcome: 'received', reference: 'BANK-1', note: 'The bank app' });
    expect(api.to(`GET ${FIN}/payments/p1`)).toHaveLength(2);
  }, 20_000);

  it('closes the refund and the payment without saving', async () => {
    mockApi(routes());
    page();
    const drawer = await open();
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Refund' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Refund PAY-1' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Refund PAY-1' })).not.toBeInTheDocument());
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('emails and downloads the receipt, and says when it could not', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/payments/p1/receipt`]: { sent: true }, [`GET ${FIN}/payments/p1/receipt`]: pdfResponse }));
    page();
    const drawer = await open();
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Email receipt' }));
    await toast('The receipt is on its way.');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Receipt PDF' }));
    await waitFor(() => expect(URL.createObjectURL).toHaveBeenCalled());
    api.set(`POST ${FIN}/payments/p1/receipt`, { status: 422, body: { error: 'Just sent. Try again in a minute.' } });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Email receipt' }));
    await toast('Just sent. Try again in a minute.');
    api.set(`GET ${FIN}/payments/p1/receipt`, () => new Response('oops', { status: 502 }));
    await userEvent.click(within(drawer).getByRole('button', { name: 'Receipt PDF' }));
    await toast('The PDF could not be made. Please try again.');
  });

  it('lets members read: no refund; an unpaid payment has no receipt and says so when empty', async () => {
    const waiting = record({ total: 10, status: 'pending' }, { id: 'p1' });
    const api = mockApi(routes());
    page(member);
    expect(await screen.findByText(/Only an owner or admin/)).toBeInTheDocument();
    const drawer = await open();
    expect(await within(drawer).findByRole('button', { name: 'Receipt PDF' })).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Refund' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    api.set(`GET ${FIN}/payments/p1`, detail({ record: waiting, invoices: [], refunds: [], story: [], progress: noSteps, free: 0 }));
    await userEvent.click(await screen.findByText('PAY-1'));
    const second = await screen.findByRole('dialog', { name: 'Payment' });
    expect(await within(second).findByText('It pays no invoice.')).toBeInTheDocument();
    expect(within(second).getByText('No refund.')).toBeInTheDocument();
    expect(within(second).getByText('Nothing yet.')).toBeInTheDocument();
    expect(within(second).queryByRole('button', { name: 'Receipt PDF' })).not.toBeInTheDocument();
  });

  it('shows failed loads, and keeps the records with their form in a second tab', async () => {
    mockApi(routes({ [`GET ${FIN}/payments/summary`]: { status: 500, body: { error: 'Totals are not answering.' } }, [`GET ${FIN}/payments/p1`]: { status: 404, body: { error: 'This payment is gone.' } } }));
    page();
    expect(await screen.findByText('Totals are not answering.')).toBeInTheDocument();
    await userEvent.click(await screen.findByText('PAY-1'));
    expect(await screen.findByText('This payment is gone.')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('tab', { name: 'Add or correct' }));
    expect(await screen.findByText('Payment records')).toBeInTheDocument();
  });
});
