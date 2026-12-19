import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, byStatus, definition, FIN, M, member, settingsAnswer, toast } from './fixtures.ts';
import { Payouts } from './Payouts.tsx';

const pending = record({ payee: 'Studio Nine', kind: 'partner', collected: 4000, amountRequested: 5000, status: 'pending' }, { id: 'p1' });
const approved = record({ payee: 'Kiln Co', kind: 'supplier', amountRequested: 900, approvedAmount: 900, status: 'approved' }, { id: 'p2' });
const due = {
  today: { count: 1, total: 900 }, later: { count: 2, total: 300 },
  rows: [
    { module: 'payouts', id: 'p2', payee: 'Kiln Co', kind: 'supplier', amount: 900, dueOn: '2026-12-01', late: true, due: true },
    { module: 'withdrawals', id: 'w5', payee: null, kind: null, amount: 300, dueOn: '2030-01-04', late: false, due: false },
  ],
};
const failed = record({ payee: 'Om', amountRequested: 70, approvedAmount: 70, status: 'failed', notes: 'IFSC rejected', attempts: 2 }, { id: 'p3' });
const page = (session = admin) => renderPage(<Payouts title="Payouts" />, { session, definition });
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${M('payouts')}`]: byStatus({ pending: [pending], approved: [approved] }),
  [`GET ${FIN}/settings`]: settingsAnswer(),
  [`GET ${FIN}/due`]: due,
  ...over,
});

describe('Payouts', () => {
  it('lists what waits for review and what waits to be paid', async () => {
    mockApi(routes());
    page();
    const review = await screen.findByRole('table', { name: 'Waiting for review' });
    expect(within(review).getByText('Studio Nine')).toBeInTheDocument();
    expect(within(review).getByRole('button', { name: 'Review' })).toBeInTheDocument();
    const toPay = await screen.findByRole('table', { name: 'Approved, to pay' });
    expect(within(toPay).getByText('Kiln Co')).toBeInTheDocument();
  });

  it('says what is due when, and shows when that does not load', async () => {
    const api = mockApi(routes());
    const first = page();
    const table = await screen.findByRole('table', { name: 'Due to pay' });
    expect(within(table).getByText('Late')).toBeInTheDocument();
    expect(within(table).getByText('Withdrawal')).toBeInTheDocument();
    expect(screen.getByText('1 payment')).toBeInTheDocument();
    expect(screen.getByText('2 payments')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${FIN}/due`, { today: { count: 0, total: 0 }, later: { count: 0, total: 0 }, rows: [] });
    const second = page();
    expect(await screen.findByText('No payment is due.')).toBeInTheDocument();
    second.unmount();
    api.set(`GET ${FIN}/due`, { status: 500, body: { error: 'Payments are down.' } });
    page();
    expect(await screen.findByText('Payments are down.')).toBeInTheDocument();
  });

  it('pays a failed release again after a question, and shows a refusal', async () => {
    const paid = `POST ${FIN}/payouts/p3/paid`;
    const odd = record({ payee: 'Uma', approvedAmount: 5, status: 'failed' }, { id: 'p4' });
    const api = mockApi(routes({ [`GET ${M('payouts')}`]: byStatus({ failed: [failed, odd] }), [paid]: { status: 409, body: { error: 'Only a failed release can be paid again.' } } }));
    page();
    const table = await screen.findByRole('table', { name: 'Failed' });
    expect(within(table).getByText('IFSC rejected')).toBeInTheDocument();
    expect(within(table).getByText('—')).toBeInTheDocument();
    const again = async (answer: string) => {
      await userEvent.click(within(screen.getByRole('table', { name: 'Failed' })).getAllByRole('button', { name: 'Pay again' })[0]!);
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Pay again: Om?' })).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await again('Cancel');
    expect(api.to(paid)).toHaveLength(0);
    await again('Pay again');
    await toast('Only a failed release can be paid again.');
    api.set(paid, { record: failed });
    await again('Pay again');
    await toast('Om will be paid again.');
    expect(api.to(paid)[1]?.body).toEqual({ outcome: 'retry', reference: '', note: '' });
    expect(api.to(`GET ${FIN}/due`)).toHaveLength(2);
  }, 30_000);

  it('lets members see but not decide', async () => {
    mockApi(routes());
    page(member);
    await screen.findByRole('table', { name: 'Waiting for review' });
    expect(screen.getByText('Only an owner or admin of the organization can make these decisions.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Review' })).not.toBeInTheDocument();
  });

  it('asks who funds a shortfall before approving it', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/payouts/p1/review`]: { record: pending } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Review' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(/1,000.00 more than was collected/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve' }));
    expect(await within(dialog).findByText('Say who funds the shortfall (at least 10 characters).')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/payouts/p1/review`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText('Who funds the shortfall'), 'Marketing budget covers it');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve' }));
    await screen.findByRole('table', { name: 'Waiting for review' });
    expect(api.to(`POST ${FIN}/payouts/p1/review`)[0]?.body).toEqual({
      status: 'approved', approvalType: 'full', approvedAmount: null, approvalReason: '', fundingNote: 'Marketing budget covers it',
    });
  });

  it('needs a reason to reject', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/payouts/p1/review`]: { record: pending } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Review' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Decision'));
    await userEvent.click(screen.getByRole('option', { name: 'Reject' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reject' }));
    expect(await within(dialog).findByText('A reason is required.')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/payouts/p1/review`)).toHaveLength(0);
  });

  it('records a payout with its bank reference', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/payouts/p2/paid`]: { record: approved } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Record payout' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    expect(await within(dialog).findByText('Enter the bank reference.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Bank reference'), 'UTR123');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await screen.findByRole('table', { name: 'Waiting for review' });
    expect(api.to(`POST ${FIN}/payouts/p2/paid`)[0]?.body).toEqual({ outcome: 'paid', reference: 'UTR123', note: '' });
  });

  it('keeps an approved release in the wallet of a payee with an address', async () => {
    const asha = record({ ...approved.values, payeeEmail: 'asha@x.co' }, { id: 'p8' });
    const api = mockApi(routes({ [`GET ${M('payouts')}`]: byStatus({ approved: [asha] }), [`POST ${FIN}/payouts/p8/paid`]: { record: asha } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Record payout' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Outcome'));
    await userEvent.click(screen.getByRole('option', { name: 'Not paid out: it goes to their wallet' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/payouts/p8/paid`)[0]?.body).toEqual({ outcome: 'wallet', reference: '', note: '' });
  });

  it('shows the payout schedule and saves it for admins', async () => {
    const api = mockApi(routes({ [`PUT ${FIN}/settings`]: settingsAnswer({ partnerPayoutMode: 'weekly' }) }));
    page();
    const time = await screen.findByLabelText('Payout time');
    await userEvent.clear(time);
    await userEvent.type(time, '25:00');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use a 24-hour time, like 18:00.')).toBeInTheDocument();
    await userEvent.clear(time);
    await userEvent.type(time, '17:30');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${FIN}/settings`)[0]?.body).toEqual({ partnerPayoutMode: 'immediate', supplierPayoutMode: 'immediate', payoutDay: 'mon', payoutTime: '17:30', payoutsTo: 'bank' });
  });

  it('releases part of a request for a period with nothing collected yet', async () => {
    const period = record({ payee: 'Asha Rao', kind: 'contractor', periodStart: '2026-11-01', periodEnd: '2026-11-30', amountRequested: 2000, status: 'pending' }, { id: 'p3' });
    const api = mockApi(routes({ [`GET ${M('payouts')}`]: byStatus({ pending: [period] }), [`POST ${FIN}/payouts/p3/review`]: { record: period } }));
    page();
    const table = await screen.findByRole('table', { name: 'Waiting for review' });
    expect(within(within(table).getByText('Asha Rao').closest('tr')!).getAllByRole('cell')[1]).toHaveTextContent(' – ');
    await userEvent.click(within(table).getByRole('button', { name: 'Review' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(/^Asked for .*\.$/)).not.toHaveTextContent('collected');
    await userEvent.click(within(dialog).getByLabelText('Release'));
    await userEvent.click(await screen.findByRole('option', { name: 'In part' }));
    await userEvent.type(within(dialog).getByLabelText('Amount to release'), '1200');
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Half the hours are disputed');
    expect(within(dialog).queryByLabelText('Who funds the shortfall')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/payouts/p3/review`)[0]?.body).toEqual({
      status: 'approved', approvalType: 'partial', approvedAmount: 1200, approvalReason: 'Half the hours are disputed', fundingNote: '',
    });
  }, 20_000);

  it('asks who funds a part above what was collected', async () => {
    mockApi(routes());
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Review' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Release'));
    await userEvent.click(await screen.findByRole('option', { name: 'In part' }));
    expect(within(dialog).queryByLabelText('Who funds the shortfall')).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Amount to release'), '4500');
    expect(within(dialog).getByText(/500\.00 more than was collected/)).toBeInTheDocument();
  });

  it('cancels a review and a payout, and records a failed payout with what went wrong', async () => {
    const unasked = record({ payee: 'Blank Ltd', kind: 'supplier', status: 'pending' }, { id: 'p4' });
    const api = mockApi(routes({ [`GET ${M('payouts')}`]: byStatus({ pending: [unasked], approved: [approved] }), [`POST ${FIN}/payouts/p2/paid`]: { record: approved } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Review' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Record payout' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Record payout' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Outcome'));
    await userEvent.click(await screen.findByRole('option', { name: 'Failed' }));
    await userEvent.type(within(dialog).getByLabelText('What went wrong'), 'IFSC rejected');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/payouts/p2/paid`)[0]?.body).toEqual({ outcome: 'failed', reference: '', note: 'IFSC rejected' });
    expect(api.calls.filter((c) => c.path.endsWith('/review'))).toHaveLength(0);
  }, 20_000);
});
