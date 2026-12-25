import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { canEdit, Expenses, matching } from './Expenses.tsx';
import { definition, member, ME } from './fixtures.ts';

const bill = { id: 'f1', name: 'bill.pdf', size: 4, mime: 'application/pdf' };
const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload }));

const MINE = `${ME}/records/expense-claims`;
const MODULE = '/api/o/acme/m/expense-claims';
const open = record({ description: 'Client lunch', employee: 'asha@acme.com', amount: 1200, category: 'meals', date: '2026-11-02', status: 'submitted' }, { id: 'e1', version: 3 });
const approved = record({ description: 'Train to Pune', employee: 'asha@acme.com', amount: 800, category: 'travel', date: '2026-10-20', status: 'approved', managerDecision: 'approved', managerBy: 'Meera Iyer', receipt: 'https://bills.example/1' }, { id: 'e2' });
const paid = record({ description: 'Course', employee: 'asha@acme.com', amount: 5000, category: 'training', date: '2026-09-01', status: 'paid' }, { id: 'e3' });
const page = () => renderPage(<Expenses title="Expenses" />, { definition, session: member });

describe('Expenses', () => {
  it('can change a claim only until Finance decides it', () => {
    expect([open, approved, paid].map(canEdit)).toEqual([true, false, false]);
  });

  it('adds up the claims by where they stand', async () => {
    mockApi({ [`GET ${MINE}`]: { items: [open, approved, paid] } });
    page();
    expect(await screen.findByText('Client lunch')).toBeInTheDocument();
    expect(screen.getByText('Meals')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Edit' })).toHaveLength(1);
    expect(screen.getByRole('link', { name: 'Open the receipt of Train to Pune' })).toHaveAttribute('href', 'https://bills.example/1');
    expect(screen.getAllByText('Not attached')).toHaveLength(2);
    expect(screen.getByText('Meera Iyer approved it')).toBeInTheDocument();
  });

  it('checks a new claim and sends it for the signed-in employee', async () => {
    upload.mockResolvedValue(bill);
    const api = mockApi({ [`GET ${MINE}`]: { items: [] }, [`POST ${MODULE}`]: { record: open } });
    page();
    expect(await screen.findByText('You have not claimed any expenses yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New claim' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Submit claim' }));
    expect(await within(dialog).findByText('Say what the money was spent on')).toBeInTheDocument();
    expect(within(dialog).getByText('Enter an amount greater than 0')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('What was it for'), 'Client lunch');
    await userEvent.type(within(dialog).getByLabelText('Amount'), '1200');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Payment details and notes' }));
    await userEvent.type(within(dialog).getByLabelText('Paid to'), 'Cafe One');
    await userEvent.click(within(dialog).getByLabelText('Paid with'));
    await userEvent.click(screen.getByRole('option', { name: 'UPI' }));
    fireEvent.change(within(dialog).getByLabelText('Receipt'), { target: { files: [new File(['%PDF'], 'bill.pdf', { type: 'application/pdf' })] } });
    expect(await within(dialog).findByText('Receipt: bill.pdf')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Submit claim' }));
    await screen.findByRole('button', { name: 'New claim' });
    const body = api.to(`POST ${MODULE}`)[0]?.body as { values: Record<string, unknown> };
    expect(body.values).toMatchObject({ description: 'Client lunch', employee: 'asha@acme.com', amount: 1200, category: 'travel', merchant: 'Cafe One', paymentMethod: 'upi', billNumber: null, bill, receipt: null, notes: null, status: 'submitted' });
  });

  it('saves an open claim with its version', async () => {
    const api = mockApi({ [`GET ${MINE}`]: { items: [open] }, [`PUT ${MODULE}/e1`]: { record: open } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    const dialog = screen.getByRole('dialog');
    const amount = within(dialog).getByLabelText('Amount');
    await userEvent.clear(amount);
    await userEvent.type(amount, '1350');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await screen.findByRole('button', { name: 'New claim' });
    expect(api.to(`PUT ${MODULE}/e1`)[0]?.body).toEqual({
      values: { description: 'Client lunch', employee: 'asha@acme.com', amount: 1350, category: 'meals', date: '2026-11-02', merchant: null, paymentMethod: null, billNumber: null, bill: null, receipt: null, notes: null, status: 'submitted' },
      version: 3,
    });
  });

  it('shows a failed load with a retry', async () => {
    const api = mockApi({ [`GET ${MINE}`]: { status: 500, body: { error: 'The server is down.' } } });
    page();
    expect(await screen.findByText('The server is down.')).toBeInTheDocument();
    api.set(`GET ${MINE}`, { items: [open] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Client lunch')).toBeInTheDocument();
  });

  it('shows a category it does not know as it is, and edits a claim with no amount yet', async () => {
    const odd = record({ description: 'Gift for client', employee: 'asha@acme.com', category: 'gifts', date: '2026-11-05', status: 'submitted', managerDecision: 'approved', managerBy: 'Meera Iyer', managerNote: 'Fine' }, { id: 'e4' });
    const api = mockApi({ [`GET ${MINE}`]: { items: [odd] } });
    page();
    expect(await screen.findByText('gifts')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: 'Edit expense claim' })).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Amount')).toHaveValue('');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(api.to(`PUT ${MODULE}/e4`)).toHaveLength(0);
  });

  it('finds claims by status and words, and shows what Finance said', async () => {
    const told = record({ ...paid.values, claimNumber: 'EXP-00007', merchant: 'Udemy', reviewNote: 'Thanks', paidOn: '2026-09-05', paymentReference: 'UTR1' }, { id: 'e3' });
    const plain = record({ ...paid.values, description: 'Book', paidOn: '2026-09-06' }, { id: 'e5' });
    expect(matching([open, told], 'all', 'exp-00007 udemy')).toEqual([told]);
    expect(matching([open, told], 'submitted', 'udemy')).toEqual([]);
    mockApi({ [`GET ${MINE}`]: { items: [open, told, plain] } });
    page();
    await userEvent.click(await screen.findByRole('tab', { name: /Paid/ }));
    expect(screen.queryByText('Client lunch')).not.toBeInTheDocument();
    expect(screen.getByText('Finance: Thanks')).toBeInTheDocument();
    expect(screen.getByText(`Paid on ${formatDate('2026-09-05')}, UTR1`)).toBeInTheDocument();
    expect(screen.getByText(`Paid on ${formatDate('2026-09-06')}`)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search claims'), 'nothing like it');
    expect(await screen.findByText('No claims here.')).toBeInTheDocument();
  });

  it('withdraws a claim, and takes a receipt off again', async () => {
    const withBill = record({ ...open.values, bill }, { id: 'e1', version: 3 });
    const api = mockApi({ [`GET ${MINE}`]: { items: [withBill] }, [`POST ${ME}/expense-claims/e1/withdraw`]: { claim: open } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Remove' }));
    expect(screen.getByText('Upload the receipt (image or PDF)')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Withdraw' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Withdraw' }));
    api.set(`GET ${MINE}`, { items: [record({ ...open.values, status: 'withdrawn' }, { id: 'e1' })] });
    await userEvent.click(screen.getByRole('button', { name: 'Withdraw claim' }));
    expect(await screen.findByRole('tab', { name: /Withdrawn/ })).toHaveTextContent('1');
    expect(api.to(`POST ${ME}/expense-claims/e1/withdraw`)).toHaveLength(1);
  });
});
