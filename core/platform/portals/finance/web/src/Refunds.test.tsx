import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, definition, FIN, M, member, noSteps } from './fixtures.ts';
import { isFull, Refunds, stepsOf, withShare } from './Refunds.tsx';

const log = JSON.stringify([{ at: '2026-12-02T10:00:00Z', by: 'priya@acme.com', action: 'asked', note: 'Late' }, { at: '2026-12-03T10:00:00Z', by: 'priya@acme.com', action: 'checked' }]);
const refund = (over: Record<string, unknown> = {}) => record({ reference: 'REF-1', customer: 'Kiran', amount: 180, orderTotal: 1180, status: 'requested', attempts: 0, payment: 'p1', log, ...over }, { id: 'r1' });
const whole = record({ reference: 'REF-2', amount: 50, orderTotal: 50, status: 'failed', error: 'Bank said no', gatewayRefundId: 'rf_1' }, { id: 'r2' });
const payment = { record: record({ reference: 'PAY-1', status: 'pending' }, { id: 'p1' }), free: 0, invoices: [], refunds: [], cases: [], asked: [], story: [], progress: noSteps };
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${M('refunds')}`]: { items: [refund(), whole], total: 2, page: 1, pageSize: 25 }, 'GET /api/o/acme/views/finance.refunds': { items: [] }, [`GET ${FIN}/payments/p1`]: payment, ...over,
});
const page = (session = admin) => renderPage(<Refunds title="Refunds" />, { session, definition });
const open = async (reference: string) => {
  await userEvent.click(await screen.findByText(reference));
  return screen.findByRole('dialog', { name: reference });
};

describe('Refunds', () => {
  it('knows a full refund and reads the steps', () => {
    expect(isFull(whole)).toBe(true);
    expect(isFull(refund())).toBe(false);
    expect(isFull(record({}, { id: 'x' }))).toBe(false);
    const share = withShare([{ field: 'amount', header: 'Amount' }])[1]!;
    expect([share.value!(whole), share.value!(refund())]).toEqual(['Full', 'Partial']);
    expect(stepsOf(refund()).map((s) => s.what)).toEqual(['Asked for: Late', 'checked']);
  });

  it('moves a refund on, with a reason when it goes wrong', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/refunds/r1/step`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { note: 'Say more than that.' } } } }));
    page();
    expect(await screen.findByText('Partial')).toBeInTheDocument();
    expect(screen.getByText('Full')).toBeInTheDocument();
    const drawer = await open('REF-1');
    expect(within(drawer).getByText('Asked for: Late')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Mark as failed' }));
    const failed = await screen.findByRole('dialog', { name: 'Mark as failed: REF-1' });
    await userEvent.click(within(failed).getByRole('button', { name: 'Mark as failed' }));
    expect(await within(failed).findByText('Say why.')).toBeInTheDocument();
    await userEvent.type(within(failed).getByLabelText('What went wrong'), 'No');
    await userEvent.click(within(failed).getByRole('button', { name: 'Mark as failed' }));
    expect(await within(failed).findByText('Say more than that.')).toBeInTheDocument();
    await userEvent.click(within(failed).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /Mark as failed/ })).not.toBeInTheDocument());
    api.set(`POST ${FIN}/refunds/r1/step`, { record: refund({ status: 'refunded', gatewayRefundId: 'rf_9' }) });
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Mark as paid back' }));
    const done = await screen.findByRole('dialog', { name: 'Mark as paid back: REF-1' });
    await userEvent.type(within(done).getByLabelText('Reference'), 'rf_9');
    await userEvent.type(within(done).getByLabelText('Note'), 'By bank');
    await userEvent.click(within(done).getByRole('button', { name: 'Mark as paid back' }));
    expect(await within(drawer).findByText('rf_9')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/refunds/r1/step`).at(-1)?.body).toEqual({ outcome: 'refunded', reference: 'rf_9', note: 'By bank' });
    expect(api.to(`GET ${M('refunds')}`)).toHaveLength(2);
    expect(within(drawer).queryByRole('button', { name: 'Mark as sent' })).not.toBeInTheDocument();
  });

  it('shows why one failed and what dropping it does', async () => {
    mockApi(routes());
    page();
    const drawer = await open('REF-2');
    expect(within(drawer).getByText('Bank said no')).toBeInTheDocument();
    expect(within(drawer).getByRole('button', { name: 'Send again' })).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Open the payment' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Drop' }));
    expect(await screen.findByText(/its amount can be refunded again/)).toBeInTheDocument();
  });

  it('shows how a stuck refund is made up, its order and the other refunds', async () => {
    const breakdown = { paid: 1180, before: 0, cancelled: 500, rulePct: 10, kept: 50, back: 450, price: 380, fee: 20, tax: 50, known: true };
    const order = { number: 'SO-9', status: 'cancelled', customer: 'Kiran', items: 'Vase x 2', reason: 'Too late', total: 1180, paid: 1180, refunded: 0 };
    const api = mockApi(routes({ [`GET ${FIN}/refunds/r1`]: { record: refund(), breakdown, payment: null, others: [whole], stuckSince: '2026-12-03T10:00:00Z', order } }));
    const first = page();
    const drawer = await open('REF-1');
    expect(await within(drawer).findByText(/^Stuck: nothing happened since/)).toBeInTheDocument();
    expect(within(drawer).getByText('Kept by the rule (10%)')).toBeInTheDocument();
    expect(within(drawer).getByText('Tax in it')).toBeInTheDocument();
    expect(within(drawer).getByText('SO-9')).toBeInTheDocument();
    expect(within(drawer).getByText('REF-2 · ₹50.00')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${FIN}/refunds/r1`, { record: refund(), breakdown: { ...breakdown, rulePct: 0, known: false }, payment: null, others: [], stuckSince: null, order: null });
    page();
    const second = await open('REF-1');
    expect(await within(second).findByText('Kept')).toBeInTheDocument();
    expect(within(second).queryByText('Tax in it')).not.toBeInTheDocument();
    expect(within(second).queryByText('The order')).not.toBeInTheDocument();
  });

  it('opens its payment; members see no steps to take', async () => {
    const api = mockApi(routes());
    page(member);
    expect(await screen.findByText(/Only an owner or admin/)).toBeInTheDocument();
    const drawer = await open('REF-1');
    expect(within(drawer).queryByRole('button', { name: 'Mark as sent' })).not.toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Open the payment' }));
    const pay = await screen.findByRole('dialog', { name: 'PAY-1' });
    expect(await within(pay).findByText('It pays no invoice.')).toBeInTheDocument();
    await userEvent.click(within(pay).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'PAY-1' })).not.toBeInTheDocument());
    await userEvent.click(await within(drawer).findByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`GET ${FIN}/payments/p1`)).toHaveLength(1);
  });

  it('reloads the list after a refund made from the payment', async () => {
    const paid = record({ reference: 'PAY-1', total: 100, status: 'success' }, { id: 'p1' });
    const api = mockApi(routes({ [`GET ${FIN}/payments/p1`]: { ...payment, record: paid }, [`POST ${FIN}/payments/p1/refund`]: { payment: paid, refund: paid } }));
    page();
    const drawer = await open('REF-1');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Open the payment' }));
    await userEvent.click(await within(await screen.findByRole('dialog', { name: 'PAY-1' })).findByRole('button', { name: 'Refund' }));
    const dialog = await screen.findByRole('dialog', { name: 'Refund PAY-1' });
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Asked twice');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Refund' }));
    await waitFor(() => expect(api.to(`GET ${M('refunds')}`)).toHaveLength(2));
  });
});
