import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Options } from './api.ts';
import { admin, definition, FIN, member, toast } from './fixtures.ts';
import { Ledger, pageWords } from './Ledger.tsx';
import { choices, periods } from './LedgerFilters.tsx';

const opt = (kind: string, key: string, label: string, active = true) => ({ kind, key, label, active, sortOrder: 1, id: null, builtIn: true });
const options: Options = {
  category: [opt('category', 'TRANSPORT', 'Transport'), opt('category', 'RENT', 'Rent', false)],
  'payment-method': [opt('payment-method', 'UPI', 'UPI')],
  'compensation-method': [opt('compensation-method', 'BANK_TRANSFER', 'Bank transfer')],
  'related-type': [opt('related-type', 'CLIENT', 'Client')],
  'cost-centre': [opt('cost-centre', 'OPS', 'Operations')],
};
const refunds = JSON.stringify([{ id: 'x1', date: '2026-12-03', amount: 250, note: 'Part back', at: '' }]);
const bill = { id: 'f1', name: 'cab.pdf', mime: 'application/pdf', size: 900 };
const entry = record({
  description: 'Cab to client', date: '2026-12-02', category: 'TRANSPORT', amount: 1000, paymentMethod: 'UPI', paidBy: 'Dev', relatedType: 'CLIENT', relatedTo: 'Kiln Co', attachment: [bill],
  compensationStatus: 'partial', compensationMethod: 'BANK_TRANSFER', compensatedAmount: 400, pendingCompensation: 600, compensationDate: '2026-12-05', refunds, refundTotal: 250, netAmount: 750,
}, { id: 'l1', version: 4, createdBy: 'dev@acme.com' });
const pageOf = (items: unknown[], sums = { amount: 1000, refunded: 250, net: 750, pending: 600 }) => ({ items, total: items.length, page: 1, pageSize: 25, sums });
const names = { related: [{ type: 'CLIENT', name: 'Kiln Co', count: 3, net: 4200 }, { type: 'EVENT', name: 'Expo', count: 1, net: 90 }], vendors: ['City Cabs'], people: ['Dev', 'Asha'] };
const L = `${FIN}/ledger`;
const page = (session = admin) => renderPage(<Ledger title="Ledger" />, { session, definition });
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${L}`]: pageOf([entry]), [`GET ${L}/names`]: names, [`GET ${FIN}/expense-options`]: options, [`GET /api/o/acme/views/finance.ledger`]: { items: [] }, ...over,
});
const open = async (text = 'Cab to client') => {
  await userEvent.click(await screen.findByText(text));
  return screen.findByRole('dialog', { name: text });
};
const gone = (name: string) => waitFor(() => expect(screen.queryByRole('dialog', { name })).not.toBeInTheDocument());

/** Uploads go over XMLHttpRequest: this one answers every upload with `file`. */
function mockUploads(file: object): string[] {
  const urls: string[] = [];
  vi.stubGlobal('XMLHttpRequest', class {
    upload = {};
    status = 200;
    responseText = JSON.stringify(file);
    onload = () => undefined;
    open(_: string, url: string) { urls.push(url); }
    setRequestHeader() { return undefined; }
    send() { setTimeout(() => this.onload(), 0); }
  });
  return urls;
}

describe('Ledger', () => {
  it('offers active options, and the one a record already holds', () => {
    expect(choices(options, 'category').map((o) => o.key)).toEqual(['TRANSPORT']);
    expect(choices(options, 'category', 'RENT').map((o) => o.key)).toEqual(['TRANSPORT', 'RENT']);
    expect(choices(null, 'category', 'OLD')).toEqual([{ key: 'OLD', label: 'OLD' }]);
  });

  it('knows the periods and what the server is asked for', () => {
    expect(periods('2026-01-15').map((p) => [p.from, p.to])).toEqual([['2026-01-01', '2026-01-15'], ['2025-12-01', '2025-12-31'], ['2025-10-18', '2026-01-15'], ['', '']]);
    expect(pageWords({ search: 'cab', page: 2, pageSize: 25, sort: null, filters: [] })).toEqual({ q: 'cab', sort: '', dir: '', page: '2', pageSize: '25' });
  });

  it('shows the spend with its labels and the totals of what is chosen', async () => {
    const api = mockApi(routes());
    page();
    expect(await screen.findByText('Cab to client')).toBeInTheDocument();
    expect(await screen.findByText('Client: Kiln Co')).toBeInTheDocument();
    expect(screen.getByText('Partly paid back', { selector: '.MuiChip-label' })).toBeInTheDocument();
    expect(await screen.findByText('₹600.00')).toBeInTheDocument();
    expect(Object.fromEntries(api.to(`GET ${L}`)[0]!.query)).toEqual({ sort: 'date', dir: 'desc', page: '1', pageSize: '25' });
  });

  it('says what is spent on the record an expense is linked to', async () => {
    const linked = { ...entry, values: { ...entry.values, relatedRecord: 'customer:c1' } };
    mockApi(routes({ [`GET ${L}`]: pageOf([linked]), [`GET ${L}/records`]: { records: [{ record: 'customer:c1', name: 'Kiln Co', detail: 'Kiln Ltd', count: 3, net: 4200 }] } }));
    page();
    const panel = within(await open());
    expect(await panel.findByText('Kiln Ltd')).toBeInTheDocument();
    expect(panel.getByText('Customer in the CRM')).toBeInTheDocument();
  });

  it('shows when a supplier is paid', async () => {
    const bill1 = { ...entry, values: { ...entry.values, costCentre: 'OPS', dueDate: '2026-12-20', billStatus: 'unpaid' } };
    const bill2 = { ...entry, id: 'l2', values: { ...bill1.values, description: 'Paper', billPaidOn: '2026-12-19' } };
    mockApi(routes({ [`GET ${L}`]: pageOf([bill1, bill2]) }));
    page();
    const first = within(await open());
    expect(first.getByText('Operations')).toBeInTheDocument();
    expect(first.getByText('Pay the supplier by')).toBeInTheDocument();
    expect(first.queryByText(/, paid on /)).not.toBeInTheDocument();
    await userEvent.click(first.getByRole('button', { name: 'Close' }));
    await gone('Cab to client');
    expect(within(await open('Paper')).getByText(/, paid on /)).toBeInTheDocument();
  });

  it('narrows the list by every filter and clears them', async () => {
    const api = mockApi(routes());
    page();
    await screen.findByText('Cab to client');
    const last = () => Object.fromEntries(api.to(`GET ${L}`).at(-1)!.query);
    const choose = async (field: string, option: string) => {
      await userEvent.click(screen.getByLabelText(field));
      await userEvent.click(await screen.findByRole('option', { name: option }));
    };
    await choose('Category', 'Transport');
    await choose('Paid with', 'UPI');
    await choose('Paid back', 'Not paid back');
    await choose('Which one', 'Expo');
    await waitFor(() => expect(last()).toMatchObject({ category: 'TRANSPORT', paymentMethod: 'UPI', status: 'pending', relatedTo: 'Expo' }));
    await choose('Spent on a', 'Client');
    await waitFor(() => expect(last()).not.toHaveProperty('relatedTo'));
    await choose('Which one', 'Kiln Co');
    await choose('Paid by', 'Asha');
    await choose('Cost centre', 'Operations');
    await userEvent.click(screen.getByLabelText('Only without a bill'));
    await waitFor(() => expect(last()).toMatchObject({ relatedType: 'CLIENT', relatedTo: 'Kiln Co', paidBy: 'Asha', costCentre: 'OPS', missingBill: 'yes' }));
    await userEvent.click(screen.getByLabelText('Only without a bill'));
    await waitFor(() => expect(last()).not.toHaveProperty('missingBill'));
    const paidBy = screen.getByRole('combobox', { name: 'Paid by' });
    await userEvent.clear(paidBy);
    await waitFor(() => expect(last()).not.toHaveProperty('paidBy'));
    await userEvent.click(screen.getByRole('button', { name: 'This month' }));
    expect(screen.getByRole('button', { name: 'This month' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    await waitFor(() => expect(Object.keys(last()).sort()).toEqual(['dir', 'from', 'page', 'pageSize', 'sort', 'to']));
  }, 40_000);

  it('opens an expense with its bill, its refunds and what is owed back', async () => {
    mockApi(routes());
    page();
    const drawer = await open();
    expect(within(drawer).getByRole('link', { name: 'cab.pdf' })).toHaveAttribute('href', '/api/o/acme/files/f1');
    expect(within(drawer).getByText(/^₹250\.00 on .*: Part back$/)).toBeInTheDocument();
    expect(await within(drawer).findByText('Bank transfer')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await gone('Cab to client');
  });

  it('checks a new expense, offers the names in use and sends it with its bill', async () => {
    const urls = mockUploads({ ...bill, id: 'f9', name: 'lunch.pdf' });
    const api = mockApi(routes({ [`POST ${L}`]: { record: entry } }));
    page();
    await screen.findByText('Cab to client');
    await userEvent.click(screen.getByRole('button', { name: 'New expense' }));
    const dialog = await screen.findByRole('dialog', { name: 'New expense' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Say what it was for.')).toBeInTheDocument();
    expect(within(dialog).getByText('Pick a category.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('What was it for'), 'Team lunch');
    await userEvent.type(within(dialog).getByLabelText('Amount'), '600');
    await userEvent.click(within(dialog).getByLabelText('Category'));
    await userEvent.click(screen.getByRole('option', { name: 'Transport' }));
    await userEvent.click(within(dialog).getByLabelText('Paid with'));
    await userEvent.click(screen.getByRole('option', { name: 'UPI' }));
    await userEvent.type(within(dialog).getByLabelText('Vendor'), 'City');
    await userEvent.click(await screen.findByRole('option', { name: 'City Cabs' }));
    await userEvent.click(within(dialog).getByLabelText('Spent on a'));
    await userEvent.click(screen.getByRole('option', { name: 'Client' }));
    await userEvent.type(within(dialog).getByLabelText('Which one'), 'Kiln');
    await userEvent.click(await screen.findByRole('option', { name: 'Kiln Co' }));
    expect(within(dialog).getByText('3 expenses so far, ₹4,200.00')).toBeInTheDocument();
    const file = dialog.querySelector('input[type="file"]') as HTMLInputElement;
    await userEvent.setup({ pointerEventsCheck: 0 }).upload(file, new File(['x'], 'lunch.pdf', { type: 'application/pdf' }));
    expect(await within(dialog).findByText('lunch.pdf')).toBeInTheDocument();
    expect(urls).toEqual(['/api/o/acme/files?module=ledger&field=attachment']);
    await userEvent.type(within(dialog).getByLabelText('Paid back so far'), '700');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Cannot be more than the expense.')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Paid back so far'), { target: { value: '100' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone('New expense');
    expect(api.to(`POST ${L}`)[0]?.body).toMatchObject({
      description: 'Team lunch', amount: 600, category: 'TRANSPORT', paymentMethod: 'UPI', vendor: 'City Cabs', relatedType: 'CLIENT', relatedTo: 'Kiln Co', compensatedAmount: 100,
      compensationRejected: false, attachment: [{ id: 'f9', name: 'lunch.pdf' }],
    });
    await waitFor(() => expect(api.to(`GET ${L}`)).toHaveLength(2));
  }, 60_000);

  it('edits with the version, takes the bill off and refuses an amount below the refunds', async () => {
    const changed = { ...entry, values: { ...entry.values, description: 'Cab, corrected' } };
    const api = mockApi(routes({ [`PUT ${L}/l1`]: { record: changed } }));
    page();
    await userEvent.click(within(await open()).getByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit expense' });
    const amount = within(dialog).getByLabelText('Amount');
    fireEvent.change(amount, { target: { value: '200' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Cannot be less than the refunds already recorded.')).toBeInTheDocument();
    fireEvent.change(amount, { target: { value: '1200' } });
    fireEvent.keyUp(within(dialog).getByText('cab.pdf').closest('.MuiChip-root')!, { key: 'Delete' });
    await waitFor(() => expect(within(dialog).queryByText('cab.pdf')).not.toBeInTheDocument());
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByRole('dialog', { name: 'Cab, corrected' })).toBeInTheDocument();
    expect(api.to(`PUT ${L}/l1`)[0]?.body).toMatchObject({ amount: 1200, version: 4, compensatedAmount: 400, attachment: [] });
  }, 30_000);

  it('adds a refund up to what is left, removes one, and says when it cannot', async () => {
    const api = mockApi(routes({ [`POST ${L}/l1/refunds`]: { record: entry }, [`DELETE ${L}/l1/refunds/x1`]: { record: entry } }));
    page();
    await userEvent.click(within(await open()).getByRole('button', { name: 'Refunds' }));
    const dialog = await screen.findByRole('dialog', { name: 'Refunds on “Cab to client”' });
    const amount = () => within(dialog).getByLabelText('Refund amount');
    fireEvent.change(amount(), { target: { value: '800' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add refund' }));
    expect(await within(dialog).findByText('Refund cannot exceed the remaining expense amount.')).toBeInTheDocument();
    fireEvent.change(amount(), { target: { value: '100' } });
    fireEvent.change(within(dialog).getByLabelText('Refund date'), { target: { value: '2026-12-06' } });
    await userEvent.type(within(dialog).getByLabelText('Note'), ' Vendor credit ');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add refund' }));
    await waitFor(() => expect(api.to(`POST ${L}/l1/refunds`)).toHaveLength(1));
    expect(api.to(`POST ${L}/l1/refunds`)[0]?.body).toEqual({ date: '2026-12-06', amount: 100, note: 'Vendor credit' });
    const del = `DELETE ${L}/l1/refunds/x1`;
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(api.to(del)).toHaveLength(1));
    api.set(del, { status: 404, body: { error: 'That refund no longer exists.' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Remove' }));
    expect(await within(dialog).findByText('That refund no longer exists.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await gone('Refunds on “Cab to client”');
  }, 30_000);

  it('deletes an expense after a question, and shows a refusal', async () => {
    const del = `DELETE ${L}/l1`;
    const refusal = 'This expense was changed a moment ago. Reload it and try again.';
    const api = mockApi(routes({ [del]: { status: 409, body: { error: refusal } } }));
    page();
    const drawer = await open();
    const ask = async (answer: string) => {
      await userEvent.click(await within(drawer).findByRole('button', { name: 'Delete' }));
      const question = await screen.findByRole('dialog', { name: 'Delete “Cab to client”?' });
      await userEvent.click(within(question).getByRole('button', { name: answer }));
      await gone('Delete “Cab to client”?');
    };
    await ask('Cancel');
    expect(api.to(del)).toHaveLength(0);
    await ask('Delete');
    await toast(refusal);
    api.set(del, { deleted: 'l1' });
    await ask('Delete');
    await toast('The expense was deleted.');
    expect(api.to(del)[1]?.query.get('version')).toBe('4');
    await gone('Cab to client');
  }, 30_000);

  it('lets a member delete only their own expense that nobody paid back', async () => {
    const own = record({ description: 'Stamps', date: '2026-12-03', amount: 40 }, { id: 'l5', createdBy: 'Dev@acme.com' });
    mockApi(routes({ [`GET ${L}`]: pageOf([entry, own]) }));
    page(member);
    const paidBack = await open();
    expect(within(paidBack).queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();
    await userEvent.click(within(paidBack).getByRole('button', { name: 'Close' }));
    await gone('Cab to client');
    expect(within(await open('Stamps')).getByRole('button', { name: 'Delete' })).toBeInTheDocument();
  }, 20_000);

  it('opens an entry with no amount, bill or refund and a category no option names, and saves it', async () => {
    const bare = record({ description: 'Stamp paper', date: '2026-12-04', category: 'OLD_CAT', relatedTo: 'Archive' }, { id: 'l2', version: 1 });
    const few = { ...names, related: [{ type: 'CLIENT', name: 'Solo', count: 1, net: 10 }] };
    const api = mockApi(routes({ [`GET ${L}`]: pageOf([bare]), [`GET ${L}/names`]: few, [`PUT ${L}/l2`]: { record: bare } }));
    page();
    const drawer = await open('Stamp paper');
    expect(within(drawer).getByText('OLD_CAT')).toBeInTheDocument();
    expect(within(drawer).getByText('No bill attached. Edit the expense to add it.')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Refunds' }));
    const refundsOf = await screen.findByRole('dialog', { name: 'Refunds on “Stamp paper”' });
    expect(within(refundsOf).getByText('No refund received yet.')).toBeInTheDocument();
    await userEvent.click(within(refundsOf).getByRole('button', { name: 'Cancel' }));
    await gone('Refunds on “Stamp paper”');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Edit' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit expense' });
    expect(within(dialog).getByLabelText('Amount')).toHaveValue('');
    fireEvent.change(within(dialog).getByLabelText('Amount'), { target: { value: '50' } });
    await userEvent.click(within(dialog).getByLabelText('Paid with'));
    await userEvent.click(screen.getByRole('option', { name: 'UPI' }));
    await userEvent.click(within(dialog).getByLabelText('Spent on a'));
    await userEvent.click(screen.getByRole('option', { name: 'Client' }));
    fireEvent.change(within(dialog).getByLabelText('Which one'), { target: { value: 'Solo' } });
    expect(await within(dialog).findByText('1 expense so far, ₹10.00')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/^Paid by/), 'Asha');
    await userEvent.click(within(dialog).getByLabelText('Will not be paid back'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await gone('Edit expense');
    expect(api.to(`PUT ${L}/l2`)[0]?.body).toMatchObject({ amount: 50, category: 'OLD_CAT', paymentMethod: 'UPI', paidBy: 'Asha', compensatedAmount: 0, compensationRejected: true, attachment: [], version: 1 });
  }, 40_000);

  it('works while the options and names do not load, and closes a new expense on Cancel', async () => {
    const down = { status: 500, body: { error: 'Down.' } };
    const old = JSON.stringify([{ id: 'x2', date: '2026-12-03', amount: 100, note: '', at: '' }]);
    const quiet = record({ description: 'Printer', date: '2026-12-02', category: 'TRANSPORT', amount: 1000, refunds: old, refundTotal: 100 }, { id: 'l3' });
    const api = mockApi(routes({ [`GET ${L}`]: pageOf([quiet]), [`GET ${L}/names`]: down, [`GET ${FIN}/expense-options`]: down }));
    page();
    const drawer = await open('Printer');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Refunds' }));
    const dialog = await screen.findByRole('dialog', { name: 'Refunds on “Printer”' });
    expect(within(within(dialog).getByRole('list', { name: 'Refunds' })).getAllByRole('listitem')).toHaveLength(1);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await gone('Refunds on “Printer”');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await gone('Printer');
    await userEvent.click(screen.getByRole('button', { name: 'New expense' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'New expense' })).getByRole('button', { name: 'Cancel' }));
    await gone('New expense');
    expect(api.calls.filter((c) => c.method !== 'GET')).toHaveLength(0);
  }, 30_000);

  it('says when nothing matches, and shows a failed load with a retry', async () => {
    const api = mockApi(routes({ [`GET ${L}`]: pageOf([], { amount: 0, refunded: 0, net: 0, pending: 0 }) }));
    const { unmount } = page();
    expect(await screen.findByText('No expense matches.')).toBeInTheDocument();
    unmount();
    api.set(`GET ${L}`, { status: 500, body: { error: 'The ledger is down.' } });
    page();
    expect(await screen.findByText('The ledger is down.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});
