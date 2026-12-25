import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ComponentType } from 'react';
import { describe, expect, it } from 'vitest';
import { Bills } from './Bills.tsx';
import type { Company as CompanyAnswer, PayeeAccount, Plan, Receivables as Owed } from './books.ts';
import { Budgets } from './Budgets.tsx';
import { Company } from './Company.tsx';
import { admin, definition, docAnswer, FIN, M, member, toast } from './fixtures.ts';
import { PayeeAccounts } from './PayeeAccounts.tsx';
import { Rates } from './Rates.tsx';
import { Receivables } from './Receivables.tsx';
import { Recurring } from './Recurring.tsx';

const show = (Page: ComponentType<{ title: string }>, session = admin) => renderPage(<Page title="Page" />, { session, definition });
const put = (input: HTMLElement, value: string) => fireEvent.change(input, { target: { value } });
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const closed = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

describe('Company money', () => {
  const path = `GET ${FIN}/company`;
  const answer: CompanyAnswer = {
    from: '2026-11-01', to: '2026-12-24', billed: 9000, received: 8000, spent: 2000, profit: 6000, marginPct: 75, owedToUs: 1000, billsToPay: 400,
    months: [{ month: '2026-12', label: 'Dec 2026', billed: 9000, received: 8000, spent: 2000, profit: 6000 }],
    costs: [{ key: '#payroll', label: '', amount: 1500, sharePct: 75 }, { key: 'RENT', label: 'Rent', amount: 500, sharePct: 25 }],
  };

  it('shows the months, what is left and where it went, for the days chosen', async () => {
    const api = mockApi({ [path]: answer });
    show(Company);
    expect(await screen.findByText('75% of what came in')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Month by month' })).getByText('Dec 2026')).toBeInTheDocument();
    expect(within(screen.getByLabelText('Where it went', { selector: 'div' })).getByText('Salaries')).toBeInTheDocument();
    expect(screen.getByText('Rent')).toBeInTheDocument();
    api.set(path, { ...answer, marginPct: null, months: [], costs: [] });
    put(screen.getByLabelText('From'), '2026-12-01');
    await waitFor(() => expect(api.to(path).at(-1)!.query.get('from')).toBe('2026-12-01'));
    await waitFor(() => expect(screen.queryByText('75% of what came in')).not.toBeInTheDocument());
  });
});

describe('Money owed to you', () => {
  const path = `GET ${FIN}/receivables`;
  const answer: Owed = {
    today: '2026-12-24', total: 1500, late: 1000, count: 3,
    buckets: [{ key: 'not-due', count: 1, amount: 500, sharePct: 33.33 }, { key: 'to-30', count: 2, amount: 1000, sharePct: 66.67 }, { key: 'to-60', count: 0, amount: 0, sharePct: 0 }, { key: 'over-60', count: 0, amount: 0, sharePct: 0 }],
    customers: [{ customer: 'Kiln Co', owed: 1500, byAge: [500, 1000, 0, 0], daysLate: 40 }],
    invoices: [
      { id: 'i1', number: 'INV-1', customer: 'Kiln Co', dueDate: '2026-12-01', daysLate: 23, age: 'to-30', owed: 600, amount: 900 },
      { id: 'i2', number: 'INV-2', customer: 'Kiln Co', dueDate: '', daysLate: 0, age: 'not-due', owed: 500, amount: 500 },
    ],
  };

  it('sorts what is owed by how late it is and links each invoice', async () => {
    mockApi({ [path]: answer });
    show(Receivables);
    expect(await screen.findByRole('link', { name: 'INV-1' })).toHaveAttribute('href', '/o/acme/invoices?invoice=i1');
    expect(screen.getByText('₹600.00 of ₹900.00')).toBeInTheDocument();
    expect(screen.getByText('23 days late')).toBeInTheDocument();
    expect(screen.getByText('40 days late')).toBeInTheDocument();
    expect(screen.getByText('1 invoice, 33.33%')).toBeInTheDocument();
    expect(screen.getByText('2 invoices, 66.67%')).toBeInTheDocument();
  });
});

describe('Budget against spend', () => {
  const path = `GET ${FIN}/budget-report`;

  it('shows each cost centre of the month chosen', async () => {
    const row = (key: string, usedPct: number | null) => ({ key, label: key, budget: 100, actual: 50, left: 50, usedPct });
    const api = mockApi({
      [path]: { month: '2026-12', rows: [row('OPS', 50), row('TECH', 90), row('SALES', 120), row('', null)], total: { budget: 400, actual: 200, left: 200, usedPct: 50 } },
      [`GET ${M('budgets')}`]: { items: [], total: 0, page: 1, pageSize: 25 }, 'GET /api/o/acme/views/finance.budgets': { items: [] },
    });
    show(Budgets);
    const table = await screen.findByRole('table', { name: 'Budget against spend' });
    expect(within(table).getByText('No cost centre')).toBeInTheDocument();
    expect(within(table).getByText('Total')).toBeInTheDocument();
    expect(within(table).getByText('120%')).toBeInTheDocument();
    const month = screen.getByLabelText('Month');
    put(month, '');
    api.set(path, { month: '2026-11', rows: [], total: { budget: 0, actual: 0, left: 0, usedPct: null } });
    put(month, '2026-11');
    expect(await screen.findByText('No budget and no spend in this month.')).toBeInTheDocument();
    expect(api.to(path).at(-1)!.query.get('month')).toBe('2026-11');
  });
});

describe('Exchange rates', () => {
  const path = `${FIN}/rates`;
  const answer = { own: 'INR', rates: [{ currency: 'USD', day: '2026-12-01', rate: 83.5, by: 'priya@acme.com' }] };

  it('writes a rate down and deletes one', async () => {
    const api = mockApi({ [`GET ${path}`]: answer, [`PUT ${path}`]: answer });
    show(Rates);
    expect(await screen.findByText('83.5')).toBeInTheDocument();
    await press('New rate');
    let dialog = await screen.findByRole('dialog', { name: 'New rate' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter a rate greater than 0.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await closed();
    await press('New rate');
    dialog = await screen.findByRole('dialog', { name: 'New rate' });
    put(within(dialog).getByLabelText('Currency'), 'eur');
    put(within(dialog).getByLabelText('Counts from'), '2026-12-02');
    put(within(dialog).getByLabelText('One unit is worth (INR)'), '90.25');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`PUT ${path}`)[0]!.body).toEqual({ currency: 'EUR', day: '2026-12-02', rate: 90.25 });
    await press(/^Delete USD/);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await closed();
    await press(/^Delete USD/);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await toast('The rate is deleted.');
    expect(api.to(`PUT ${path}`)[1]!.body).toEqual({ currency: 'USD', day: '2026-12-01', rate: null });
  }, 20_000);

  it('lets a member only read', async () => {
    mockApi({ [`GET ${path}`]: answer });
    show(Rates, member);
    expect(await screen.findByText('USD')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /rate|Delete/ })).not.toBeInTheDocument();
  });
});

describe('Bills to pay', () => {
  const bill = (id: string, values: Record<string, unknown>) => record({ description: 'Paper', amount: 300, billStatus: 'unpaid', dueDate: '2026-12-01', ...values }, { id });
  const sum = (count: number, amount: number) => ({ count, amount });
  const answer = {
    today: '2026-12-24', owed: sum(2, 550), late: sum(1, 250), soon: sum(1, 300),
    open: [bill('b1', { vendor: 'Kiln Co', netAmount: 250, reference: 'KC-1' }), bill('b2', { dueDate: '2026-12-26' })], paid: [bill('b3', { vendor: 'Mill', billStatus: 'paid', billPaidOn: '2026-12-10' })],
  };

  it('marks a bill paid on its day, and open again', async () => {
    const api = mockApi({ [`GET ${FIN}/bills`]: answer, [`POST ${FIN}/bills/b1/paid`]: { record: bill('b1', {}) }, [`POST ${FIN}/bills/b3/paid`]: { record: bill('b3', {}) } });
    show(Bills);
    await userEvent.click(await screen.findByRole('button', { name: 'Mark paid: Kiln Co: Paper' }));
    let dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Kiln Co: Paper · ₹250.00')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await closed();
    await press('Mark paid: Kiln Co: Paper');
    dialog = await screen.findByRole('dialog');
    put(within(dialog).getByLabelText('Paid on'), '2026-12-20');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark paid' }));
    await closed();
    expect(api.to(`POST ${FIN}/bills/b1/paid`)[0]!.body).toEqual({ paidOn: '2026-12-20', undo: false });
    await press('Not paid after all: Mill: Paper');
    await toast('The bill is open again.');
    expect(api.to(`POST ${FIN}/bills/b3/paid`)[0]!.body).toEqual({ paidOn: '', undo: true });
    expect(screen.getAllByText('Late')).toHaveLength(2);
  });

  it('shows a member the bills without the buttons', async () => {
    mockApi({ [`GET ${FIN}/bills`]: answer });
    show(Bills, member);
    expect(await screen.findByText('KC-1')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /paid/i })).not.toBeInTheDocument();
  });
});

describe('Accounts from payees', () => {
  const path = `GET ${FIN}/payee-accounts`;
  const account = (id: string, over: Partial<PayeeAccount> = {}): PayeeAccount => ({
    id, email: `${id}@mail.in`, holder: 'Asha Rao', method: 'imps', ifsc: 'HDFC0001234', upi: '', number: '••••6789', status: 'waiting', at: '2026-12-20T10:00:00Z',
    registeredName: '', reference: '', note: '', checkedBy: '', checkedAt: '', match: 0, ...over,
  });
  const done = { checkedBy: 'priya@acme.com', checkedAt: '2026-12-21T10:00:00Z' };
  const accounts = [
    account('asha'), account('ravi', { method: 'upi', upi: 'r••i@okaxis', ifsc: '', number: '', holder: '' }),
    account('dev', { ...done, status: 'verified', registeredName: 'DEV SHAH', match: 70, reference: 'IMPS-1', note: 'Called' }), account('mina', { ...done, status: 'failed' }),
  ];

  it('checks an account with the bank and shows the number when asked', async () => {
    const api = mockApi({
      [path]: { waiting: 2, accounts }, [`POST ${FIN}/payee-accounts/asha/check`]: { account: account('asha', { match: 92 }) }, [`POST ${FIN}/payee-accounts/asha/number`]: { accountNumber: '50100123456789' },
    });
    show(PayeeAccounts);
    expect(await screen.findByText('70% match')).toBeInTheDocument();
    expect(screen.getByText('IMPS-1 · Called')).toBeInTheDocument();
    await press('Check the account of ravi@mail.in');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await closed();
    await press('Check the account of asha@mail.in');
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: /reveal/i }));
    expect(await within(dialog).findByText('50100123456789')).toBeInTheDocument();
    put(within(dialog).getByLabelText('Name at the bank'), 'ASHA RAO');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Record the check' }));
    await toast('The account is checked. The names match 92%.');
    expect(api.to(`POST ${FIN}/payee-accounts/asha/check`)[0]!.body).toEqual({ outcome: 'verified', registeredName: 'ASHA RAO', reference: '', note: '' });
    expect(api.to(path).length).toBeGreaterThan(1);
  }, 20_000);

  it('lets a member only read', async () => {
    mockApi({ [path]: { waiting: 2, accounts } });
    show(PayeeAccounts, member);
    expect(await screen.findByText('asha@mail.in')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Check/ })).not.toBeInTheDocument();
  });
});

describe('Recurring invoices', () => {
  const root = `${FIN}/recurring`;
  const { items: _items, ...words } = { items: [], customer: 'Kiln Co', customerEmail: '', customerPhone: '', billingAddress: '', customerTaxId: '', reference: '', taxInclusive: false, issueDate: '', dueDate: '', paymentUrl: '', terms: '', notes: '', placeOfSupply: '27' };
  const plan = (id: string, over: Partial<Plan> = {}): Plan => ({
    id, made: 0, invoice: { ...words, lines: [{ description: 'Retainer for {month}', unit: 'month', quantity: 1, unitPrice: 500, discountPct: 0, tax: 'r1', hsn: '998311' }, { description: 'Hosting', quantity: 1, unitPrice: 50 }] },
    every: 'monthly', startDate: '2026-12-01', endDate: '', status: 'active', next: '2027-01-01', customer: `Customer ${id}`, error: '', lastDraft: '', lastDay: '', by: 'priya@acme.com', amount: 590, ...over,
  });
  const plans = [plan('a', { made: 1, lastDraft: 'i9', lastDay: '2026-12-01' }), plan('b', { status: 'paused', error: 'Its tax rate is gone.' }), plan('c', { status: 'ended' })];
  const totals = { subtotal: 550, discount: 0, tax: 40, roundOff: 0, total: 590, taxes: [] };
  const gst = { ...docAnswer, gstStates: [{ code: '27', name: 'Maharashtra' }] };
  const routes = (over: Record<string, unknown> = {}) => ({ [`GET ${root}`]: { plans }, [`GET ${FIN}/doc-settings`]: gst, [`POST ${FIN}/invoices/preview`]: totals, ...over });

  it('makes a draft now, pauses, goes on and ends', async () => {
    const api = mockApi(routes({ [`POST ${root}/a/run`]: { plan: plans[0] }, [`POST ${root}/a/state`]: { plan: plans[0] }, [`POST ${root}/b/state`]: { plan: plans[1] } }));
    show(Recurring);
    expect(await screen.findByRole('link', { name: /^last on/ })).toHaveAttribute('href', '/o/acme/invoices?invoice=i9');
    expect(screen.getByText('Its tax rate is gone.')).toBeInTheDocument();
    await press('Make the next draft for Customer a now');
    await toast('The draft is under Invoices.');
    expect(api.to(`POST ${root}/a/run`)[0]!.body).toEqual({ next: '2027-01-01' });
    await press('Pause the invoices for Customer a');
    await toast('It is paused.');
    await press('Go on with the invoices for Customer b');
    await toast('It goes on.');
    await press('End the invoices for Customer a');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await closed();
    await press('End the invoices for Customer a');
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'End' }));
    await toast('It is ended.');
    expect(api.to(`POST ${root}/a/state`).map((c) => c.body)).toEqual([{ status: 'paused' }, { status: 'ended' }]);
    expect(screen.queryByRole('button', { name: /Customer c/ })).not.toBeInTheDocument();
  }, 30_000);

  it('changes a plan with its lines as they were', async () => {
    const api = mockApi(routes({ [`POST ${root}/a`]: { plan: plans[0] } }));
    show(Recurring);
    const change = await screen.findByRole('button', { name: 'Change the invoices for Customer a' });
    await waitFor(() => expect(change).toBeEnabled());
    await userEvent.click(change);
    const dialog = await screen.findByRole('dialog', { name: 'Change the recurring invoice' });
    expect(await within(dialog).findByText('₹590.00')).toBeInTheDocument();
    expect(api.to(`POST ${FIN}/invoices/preview`)[0]!.body).not.toHaveProperty('every');
    put(within(dialog).getByLabelText('Last day'), '2026-11-01');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('The last day is before the first one.')).toBeInTheDocument();
    put(within(dialog).getByLabelText('Last day'), '2027-06-30');
    put(within(dialog).getAllByLabelText('HSN/SAC')[1]!, '9983');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`POST ${root}/a`)[0]!.body).toMatchObject({
      every: 'monthly', startDate: '2026-12-01', endDate: '2027-06-30',
      invoice: { customer: 'Kiln Co', placeOfSupply: '27', lines: [{ description: 'Retainer for {month}', quantity: 1, unitPrice: 500, tax: 'r1', hsn: '998311' }, { description: 'Hosting', hsn: '9983', unitPrice: 50 }] },
    });
  }, 30_000);

  it('starts a new one', async () => {
    const api = mockApi(routes({ [`GET ${root}`]: { plans: [] }, [`POST ${root}`]: { plan: plans[0] } }));
    show(Recurring);
    const make = await screen.findByRole('button', { name: 'New recurring invoice' });
    await waitFor(() => expect(make).toBeEnabled());
    await userEvent.click(make);
    let dialog = await screen.findByRole('dialog', { name: 'New recurring invoice' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await closed();
    await userEvent.click(make);
    dialog = await screen.findByRole('dialog', { name: 'New recurring invoice' });
    put(within(dialog).getByLabelText('Customer'), 'Kiln Co');
    put(within(dialog).getByLabelText('Description'), 'Rent {month}');
    put(within(dialog).getByLabelText('Price (₹)'), '900');
    put(within(dialog).getByLabelText('First invoice on'), '');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Pick the first day.')).toBeInTheDocument();
    put(within(dialog).getByLabelText('First invoice on'), '2027-01-01');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await closed();
    expect(api.to(`POST ${root}`)[0]!.body).toMatchObject({ every: 'monthly', startDate: '2027-01-01', endDate: '', invoice: { customer: 'Kiln Co', lines: [{ description: 'Rent {month}', unitPrice: 900 }] } });
  }, 30_000);
});
