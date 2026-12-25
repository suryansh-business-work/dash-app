import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Expenses } from './Expenses.tsx';
import { admin, byStatus, definition, FIN, M, member } from './fixtures.ts';

const submitted = record({ description: 'Client lunch', amount: 1200, category: 'meals', date: '2026-12-01', submittedBy: 'asha@acme.com', status: 'submitted', managerDecision: 'declined', managerBy: 'Ravi Kumar' }, { id: 'e1' });
const approved = record({ description: 'Train to Pune', amount: 800, category: 'travel', date: '2026-11-20', submittedBy: 'ravi@acme.com', status: 'approved', receipt: 'https://bills.example/1', managerDecision: 'approved', managerBy: 'Meera Iyer', managerNote: 'Needed' }, { id: 'e2' });
const page = (session = admin) => renderPage(<Expenses title="Employee expenses" />, { session, definition });
const sum = (count: number, total: number) => ({ count, total });
const totals = { submitted: sum(1, 1200), approved: sum(2, 1600), paidThisMonth: sum(0, 0), rejected: sum(3, 90) };
const routes = (over: Record<string, unknown> = {}) => ({ [`GET ${FIN}/expenses/summary`]: totals, [`GET ${M('expenses')}`]: byStatus({ submitted: [submitted], approved: [approved] }), ...over });

describe('Expenses', () => {
  it('shows claims to review with their receipts', async () => {
    mockApi(routes());
    page();
    const review = await screen.findByRole('table', { name: 'To review' });
    expect(within(review).getByText('Missing')).toBeInTheDocument();
    const toPay = screen.getByRole('table', { name: 'Approved, to pay' });
    expect(within(toPay).getByRole('link', { name: 'Open' })).toHaveAttribute('href', 'https://bills.example/1');
  });

  it('says what waits and was paid, and opens a claim with everything on it', async () => {
    const full = { ...approved, values: { ...approved.values, reviewedBy: 'priya@acme.com', reviewedAt: '2026-11-21T10:00:00Z', reviewNote: 'Fine' } };
    mockApi(routes({ [`GET ${M('expenses')}`]: byStatus({ submitted: [submitted], approved: [full] }) }));
    page(member);
    expect(await screen.findByText('₹1,600.00')).toBeInTheDocument();
    expect(screen.getByText('1 claim')).toBeInTheDocument();
    expect(screen.getByText('3 claims')).toBeInTheDocument();
    const details = async (table: string, name: string) => {
      await userEvent.click(within(await screen.findByRole('table', { name: table })).getByRole('button', { name: 'Details' }));
      return screen.findByRole('dialog', { name });
    };
    const one = await details('To review', 'Client lunch');
    expect(within(one).getByText('Ravi Kumar declined it')).toBeInTheDocument();
    await userEvent.click(within(one).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    const two = await details('Approved, to pay', 'Train to Pune');
    expect(within(two).getByRole('link', { name: 'Open the receipt' })).toHaveAttribute('href', 'https://bills.example/1');
    expect(within(two).getByText('priya@acme.com')).toBeInTheDocument();
  }, 20_000);

  it('shows when the totals do not load', async () => {
    mockApi(routes({ [`GET ${FIN}/expenses/summary`]: { status: 500, body: { error: 'Totals are down.' } } }));
    page();
    expect(await screen.findByText('Totals are down.')).toBeInTheDocument();
  });

  it('rejects only with a note to the employee', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/expenses/e1/review`]: { record: submitted } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Review' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Decision'));
    await userEvent.click(screen.getByRole('option', { name: 'Reject' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reject' }));
    expect(await within(dialog).findByText('Say why: the employee reads this.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Note to the employee'), 'No receipt');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reject' }));
    await screen.findByRole('table', { name: 'To review' });
    expect(api.to(`POST ${FIN}/expenses/e1/review`)[0]?.body).toEqual({ decision: 'rejected', note: 'No receipt' });
  });

  it('approves a part of a claim with a word on why, and shows both amounts', async () => {
    const part = { ...approved, values: { ...approved.values, approvedAmount: 500 } };
    const none = record({ description: 'No amount', status: 'submitted', date: '2026-12-02' }, { id: 'e4' });
    const api = mockApi(routes({ [`GET ${M('expenses')}`]: byStatus({ submitted: [submitted, none], approved: [part] }), [`POST ${FIN}/expenses/e1/review`]: { record: submitted } }));
    page();
    expect(await screen.findByText('₹500.00 of ₹800.00')).toBeInTheDocument();
    const review = await screen.findAllByRole('button', { name: 'Review' });
    await userEvent.click(review[1]!);
    expect(within(screen.getByRole('dialog')).getByLabelText('Amount to pay back')).toHaveValue('0');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(review[0]!);
    const dialog = screen.getByRole('dialog');
    const pays = within(dialog).getByLabelText('Amount to pay back');
    await userEvent.clear(pays);
    await userEvent.type(pays, '1000');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve' }));
    expect(await within(dialog).findByText('Say why it is less: the employee reads this.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Note to the employee'), 'No alcohol');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/expenses/e1/review`)[0]?.body).toEqual({ decision: 'approved', approvedAmount: 1000, note: 'No alcohol' });
  }, 20_000);

  it('records the payment of an approved claim', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/expenses/e2/paid`]: { record: approved } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Mark paid' }));
    const dialog = screen.getByRole('dialog');
    const paidOn = within(dialog).getByLabelText('Paid on');
    await userEvent.clear(paidOn);
    await userEvent.type(paidOn, '2026-12-10');
    await userEvent.type(within(dialog).getByLabelText('Payment reference'), 'NEFT-1');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark paid' }));
    await screen.findByRole('table', { name: 'Approved, to pay' });
    expect(api.to(`POST ${FIN}/expenses/e2/paid`)[0]?.body).toEqual({ paidOn: '2026-12-10', reference: 'NEFT-1' });
  });

  it('keeps members to reading', async () => {
    mockApi(routes());
    page(member);
    await screen.findByRole('table', { name: 'To review' });
    expect(screen.queryByRole('button', { name: 'Review' })).not.toBeInTheDocument();
  });

  it('approves without a note, and needs a pay day', async () => {
    const anonymous = record({ description: 'Printer ink', amount: 300, category: 'office', date: '2026-12-02', status: 'submitted', managerDecision: 'declined', managerBy: 'Meera Iyer' }, { id: 'e3' });
    const api = mockApi(routes({
      [`GET ${M('expenses')}`]: byStatus({ submitted: [anonymous], approved: [approved] }),
      [`POST ${FIN}/expenses/e3/review`]: { record: anonymous },
    }));
    page();
    const review = await screen.findByRole('table', { name: 'To review' });
    expect(within(review).getByText('—')).toBeInTheDocument();
    await userEvent.click(within(review).getByRole('button', { name: 'Review' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/expenses/e3/review`)[0]?.body).toEqual({ decision: 'approved', approvedAmount: 300, note: '' });

    await userEvent.click(screen.getByRole('button', { name: 'Mark paid' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.clear(within(dialog).getByLabelText('Paid on'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark paid' }));
    expect(await within(dialog).findByText('Pick the day it was paid.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/expenses/e2/paid`)).toHaveLength(0);
  }, 20_000);
});
