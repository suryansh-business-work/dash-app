import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { admin, byStatus, definition, FIN, M, member, settingsAnswer, toast } from './fixtures.ts';
import { accountText, Withdrawals } from './Withdrawals.tsx';

const log = JSON.stringify([{ at: '2026-12-01T10:00:00Z', by: 'priya@acme.com', action: 'approved', note: null }]);
const pending = record({ payee: 'Ravi', payeeType: 'partner', amountRequested: 3000, method: 'imps', accountHolder: 'Ravi Kumar', accountNumber: '123456789012', ifsc: 'HDFC0001234', accountVerified: false, status: 'pending' }, { id: 'w1' });
const approved = record({ payee: 'Meena', payeeType: 'supplier', amountRequested: 800, approvedAmount: 800, method: 'upi', upiId: 'meena@okbank', accountVerified: true, status: 'approved', log }, { id: 'w2' });
const page = (session = admin) => renderPage(<Withdrawals title="Withdrawals" />, { session, definition });
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${M('withdrawals')}`]: byStatus({ pending: [pending], approved: [approved] }),
  [`GET ${FIN}/settings`]: settingsAnswer(),
  [`GET ${FIN}/due`]: { today: { count: 0, total: 0 }, later: { count: 0, total: 0 }, rows: [] },
  ...over,
});

describe('Withdrawals', () => {
  it('shows accounts masked, and whether they are verified', async () => {
    expect(accountText(pending)).toBe('Ravi Kumar ••••9012 HDFC0001234');
    expect(accountText(approved)).toBe('meena@okbank');
    mockApi(routes());
    page();
    const waiting = await screen.findByRole('table', { name: 'Waiting for a decision' });
    expect(within(waiting).getByText(/\(not verified\)/)).toBeInTheDocument();
  });

  it('checks a partial approval and the acknowledgement of an unverified account', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/withdrawals/w1/decide`]: { record: pending } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Decide' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('This account is not verified.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Decision'));
    await userEvent.click(screen.getByRole('option', { name: 'Approve part' }));
    await userEvent.type(within(dialog).getByLabelText('Amount to approve'), '3000');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve part' }));
    expect(await within(dialog).findByText('A partial approval is less than what was asked for.')).toBeInTheDocument();
    expect(within(dialog).getByText('Say why: the payee reads this.')).toBeInTheDocument();
    expect(within(dialog).getByText('Confirm you checked this account: it is not verified.')).toBeInTheDocument();
    const amount = within(dialog).getByLabelText('Amount to approve');
    await userEvent.clear(amount);
    await userEvent.type(amount, '1500');
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Half now');
    await userEvent.click(within(dialog).getByLabelText('I checked this account with the payee'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve part' }));
    await screen.findByRole('table', { name: 'Waiting for a decision' });
    expect(api.to(`POST ${FIN}/withdrawals/w1/decide`)[0]?.body).toEqual({ decision: 'partial', approvedAmount: '1500', reason: 'Half now', acknowledgeUnverifiedAccount: true });
  });

  it('approves all of it for a verified account', async () => {
    const sure = record({ ...pending.values, accountVerified: true }, { id: 'w1' });
    const api = mockApi(routes({ [`GET ${M('withdrawals')}`]: byStatus({ pending: [sure] }), [`POST ${FIN}/withdrawals/w1/decide`]: { record: sure } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Decide' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/withdrawals/w1/decide`)[0]?.body).toEqual({ decision: 'approve', approvedAmount: '', reason: '', acknowledgeUnverifiedAccount: false });
  });

  it('reveals the full account number to a manager who is deciding', async () => {
    const masked = record({ ...pending.values, accountNumber: '•••• 9012' }, { id: 'w1' });
    const api = mockApi(routes({ [`GET ${M('withdrawals')}`]: byStatus({ pending: [masked] }), [`POST ${FIN}/withdrawals/w1/account`]: { accountNumber: '123456789012' } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Decide' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('•••• 9012')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reveal' }));
    expect(await within(dialog).findByText('123456789012')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/withdrawals/w1/account`)).toHaveLength(1);
  });

  it('shows the log and records a failed payout with its reason', async () => {
    const api = mockApi(routes({ [`POST ${FIN}/withdrawals/w2/settle`]: { record: approved } }));
    page();
    const toPay = await screen.findByRole('table', { name: 'Approved, to pay' });
    await userEvent.click(within(toPay).getByRole('button', { name: 'Log' }));
    expect(await screen.findByText('approved by priya@acme.com')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await userEvent.click(within(toPay).getByRole('button', { name: 'Record payout' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByLabelText('Outcome'));
    await userEvent.click(screen.getByRole('option', { name: 'Failed' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    expect(await within(dialog).findByText('Say why the payout failed.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Why it failed'), 'Account closed');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await screen.findByRole('table', { name: 'Approved, to pay' });
    expect(api.to(`POST ${FIN}/withdrawals/w2/settle`)[0]?.body).toEqual({ outcome: 'failed', reference: '', note: 'Account closed' });
  });

  it('sends a failed one again', async () => {
    const back = record({ payee: 'Tara', approvedAmount: 90, status: 'failed', failureReason: 'Account closed', method: 'upi', upiId: 'tara@okbank' }, { id: 'w7' });
    const settle = `POST ${FIN}/withdrawals/w7/settle`;
    const api = mockApi(routes({ [`GET ${M('withdrawals')}`]: byStatus({ failed: [back] }), [settle]: { record: back } }));
    page();
    const table = await screen.findByRole('table', { name: 'Failed' });
    expect(within(table).getByText('Account closed')).toBeInTheDocument();
    await userEvent.click(within(table).getByRole('button', { name: 'Send again' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Send again: Tara?' })).getByRole('button', { name: 'Send again' }));
    await toast('Tara will be paid again.');
    expect(api.to(settle)[0]?.body).toEqual({ outcome: 'processing', reference: '', note: '' });
  }, 20_000);

  it('rejects one the bank sent back', async () => {
    const back = record({ payee: 'Tara', amountRequested: 90, approvedAmount: 90, status: 'failed', accountVerified: true, method: 'upi', upiId: 'tara@okbank' }, { id: 'w7' });
    const decide = `POST ${FIN}/withdrawals/w7/decide`;
    const api = mockApi(routes({ [`GET ${M('withdrawals')}`]: byStatus({ failed: [back] }), [decide]: { record: back } }));
    page();
    await userEvent.click(within(await screen.findByRole('table', { name: 'Failed' })).getByRole('button', { name: 'Reject' }));
    const dialog = await screen.findByRole('dialog', { name: 'Withdrawal by Tara' });
    expect(within(dialog).getByText('When it came from their wallet, the money goes back there.')).toBeInTheDocument();
    expect(within(dialog).queryByLabelText('Decision')).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Account closed');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reject' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(decide)[0]?.body).toMatchObject({ decision: 'reject', reason: 'Account closed' });
  });

  it('keeps members to reading', async () => {
    mockApi(routes());
    page(member);
    await screen.findByRole('table', { name: 'Waiting for a decision' });
    expect(screen.queryByRole('button', { name: 'Decide' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
    expect(screen.getByLabelText('Partners (₹)')).toBeDisabled();
  });

  it('checks the minimums before saving them', async () => {
    const api = mockApi(routes({ [`PUT ${FIN}/settings`]: settingsAnswer() }));
    page();
    const partners = await screen.findByLabelText('Partners (₹)');
    await userEvent.clear(partners);
    await userEvent.type(partners, '2000000');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText(/^Enter a whole number from 0 to/)).toBeInTheDocument();
    expect(api.to(`PUT ${FIN}/settings`)).toHaveLength(0);
  });

  it('cancels a decision, shows an empty log and one with notes, and records a paid payout only with its UTR', async () => {
    const unasked = record({ payee: 'Sita', payeeType: 'affiliate', method: 'upi', upiId: 'sita@okbank', accountVerified: true, status: 'pending' }, { id: 'w5' });
    const noLog = record({ payee: 'Arun', payeeType: 'partner', approvedAmount: 500, method: 'upi', upiId: 'arun@okbank', accountVerified: true, status: 'partially-approved' }, { id: 'w3' });
    const noted = JSON.stringify([{ at: '2026-12-02T10:00:00Z', by: 'priya@acme.com', action: 'processing', note: 'Bank asked for KYC' }]);
    const atBank = record({ payee: 'Lata', payeeType: 'supplier', approvedAmount: 700, method: 'upi', upiId: 'lata@okbank', accountVerified: true, status: 'processing', log: noted }, { id: 'w4' });
    const api = mockApi(routes({
      [`GET ${M('withdrawals')}`]: byStatus({ pending: [unasked], 'partially-approved': [noLog], processing: [atBank] }),
      [`POST ${FIN}/withdrawals/w3/settle`]: { record: noLog },
    }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Decide' }));
    expect(within(screen.getByRole('dialog')).queryByText('This account is not verified.')).not.toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const part = screen.getByRole('table', { name: 'Approved in part, to pay' });
    await userEvent.click(within(part).getByRole('button', { name: 'Log' }));
    expect(await screen.findByText('Nothing has happened yet.')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(screen.getByRole('table', { name: 'At the bank' })).getByRole('button', { name: 'Log' }));
    expect(await screen.findByText(/ · Bank asked for KYC$/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(within(part).getByRole('button', { name: 'Record payout' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(part).getByRole('button', { name: 'Record payout' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    expect(await within(dialog).findByText('Enter the bank reference.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Bank reference'), 'UTR77');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${FIN}/withdrawals/w3/settle`)[0]?.body).toEqual({ outcome: 'paid', reference: 'UTR77', note: '' });
  }, 30_000);
});
