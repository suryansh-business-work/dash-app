import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { ExpenseDashboard } from './ExpenseDashboard.tsx';
import { admin, definition, FIN, member, settingsAnswer, noSteps } from './fixtures.ts';
import { RoundOffs } from './RoundOffs.tsx';
import { formatMetric, Startup } from './Startup.tsx';

const metrics = {
  total_revenue: { value: 2000, deltaPct: 33.33, series: [{ label: 'Dec 26', value: 2000 }] },
  mrr: { value: 2000 }, arr: { value: 24000 }, runway_months: { value: 0 }, break_even_status: { value: 1 }, profit_margin_pct: { value: 12.5 },
  total_expenses: { value: 700, series: [{ label: 'Dec 26', value: 700 }] },
};
const startup = { from: '2026-12-01', to: '2026-12-12', metrics, settings: { cashInBank: 0, fixedExpensesMonthly: 0, adSpend: 0 }, own: [
  { key: 'nps', label: 'NPS', unit: 'number', group: 'Product', meaning: '', formula: '', values: [], metric: { value: 42, deltaPct: 5 } },
  { key: 'churn', label: 'Churn', unit: 'pct', group: 'Product', meaning: '', formula: '', values: [], metric: null },
  { key: 'team', label: 'Team', unit: 'number', group: 'Product', meaning: '', formula: '', values: [], metric: { value: 7, deltaPct: null } },
], told: [
  { key: 'new_leads', label: 'New leads', metric: { value: 12, deltaPct: 20, series: [] }, since: '2026-01-04' },
  { key: 'orders', label: 'Orders', metric: { value: 3, series: [] }, since: '2026-12-03' },
] };

describe('Startup', () => {
  it('formats each kind of figure', () => {
    expect(formatMetric({ value: 12.5 }, 'pct')).toBe('12.5%');
    expect(formatMetric({ value: 0 }, 'months')).toBe('No burn');
    expect(formatMetric({ value: 7.5 }, 'months')).toBe('7.5 months');
    expect(formatMetric({ value: 0 }, 'status')).toBe('Below');
    expect(formatMetric(undefined, 'number')).toBe('0');
  });

  it('shows the metrics with their change, and the figures entered by hand', async () => {
    const api = mockApi({ [`GET ${FIN}/startup`]: startup, [`GET ${FIN}/settings`]: settingsAnswer() });
    renderPage(<Startup title="Startup dashboard" />, { session: admin, definition });
    expect(await screen.findByText('+33.33% on the previous period')).toBeInTheDocument();
    expect(screen.getByText('No burn')).toBeInTheDocument();
    const own = screen.getByText('Product, entered by hand').closest('.MuiPaper-root') as HTMLElement;
    expect(within(own).getByText('42')).toBeInTheDocument();
    expect(within(own).getByText('+5% on the previous period')).toBeInTheDocument();
    expect(within(own).getByText('No value for this period')).toBeInTheDocument();
    const told = screen.getByText('From your other portals').closest('.MuiPaper-root') as HTMLElement;
    expect(within(told).getByText('+20% on the previous period')).toBeInTheDocument();
    expect(within(told).getByText(`Counted since ${formatDate('2026-12-03')}`)).toBeInTheDocument();
    expect(api.to(`GET ${FIN}/startup`)[0]?.query.get('from')).toMatch(/^\d{4}-\d{2}-01$/);
  });

  it('checks the hand-entered figures', async () => {
    const api = mockApi({ [`GET ${FIN}/startup`]: startup, [`GET ${FIN}/settings`]: settingsAnswer(), [`PUT ${FIN}/settings`]: settingsAnswer() });
    renderPage(<Startup title="Startup dashboard" />, { session: admin, definition });
    const cash = await screen.findByLabelText('Cash in the bank (₹)');
    await userEvent.clear(cash);
    await userEvent.type(cash, '-5');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Amounts cannot be negative')).toBeInTheDocument();
    expect(api.to(`PUT ${FIN}/settings`)).toHaveLength(0);
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${FIN}/startup`]: { status: 403, body: { error: 'You are not a member of this organization.' } }, [`GET ${FIN}/settings`]: settingsAnswer() });
    renderPage(<Startup title="Startup dashboard" />, { session: member, definition });
    expect(await screen.findByText('You are not a member of this organization.')).toBeInTheDocument();
  });

  it('shows no bars and no hand-entered figures when there are none', async () => {
    mockApi({ [`GET ${FIN}/startup`]: { ...startup, metrics: { mrr: { value: 5 } }, own: [], told: [] }, [`GET ${FIN}/settings`]: settingsAnswer() });
    renderPage(<Startup title="Startup dashboard" />, { session: admin, definition });
    expect(await screen.findByText('Revenue by month')).toBeInTheDocument();
    expect(screen.getAllByText('Nothing in this period.')).toHaveLength(2);
    expect(screen.queryByText('From your other portals')).not.toBeInTheDocument();
    expect(screen.queryByText(/, entered by hand$/)).not.toBeInTheDocument();
  });
});

describe('ExpenseDashboard', () => {
  it('names the breakdowns with the option labels', async () => {
    mockApi({
      [`GET ${FIN}/ledger/dashboard`]: {
        summary: { count: 2, gross: 1500, refunds: 100, net: 1400, byCategory: [] },
        dashboard: {
          count: 2, total: 1500, byStatus: { pending: { count: 1, total: 1000 }, partial: { count: 1, total: 500 } }, totalCompensation: 200,
          pendingCompensation: 1300, currentMonth: 1500, previousMonth: 800, byCategory: [{ key: 'TRANSPORT', total: 1000, count: 1 }],
          byRelatedType: [{ key: 'UNSPECIFIED', total: 1500, count: 2 }], byCompensationMethod: [], byRelatedTo: [{ key: 'Kiln Co', total: 900, count: 1 }], byPerson: [{ key: 'Dev', total: 1500, count: 2 }],
        },
      },
      [`GET ${FIN}/expense-options`]: { category: [{ kind: 'category', key: 'TRANSPORT', label: 'Transport', active: true, sortOrder: 1, id: null, builtIn: true }] },
    });
    renderPage(<ExpenseDashboard title="Expense dashboard" />, { session: admin, definition });
    expect(await screen.findByText('Transport')).toBeInTheDocument();
    expect(screen.getByText('Kiln Co')).toBeInTheDocument();
    expect(screen.getByText('Dev')).toBeInTheDocument();
    expect(screen.getByText('Not set')).toBeInTheDocument();
    expect(screen.getByText('Still owed back')).toBeInTheDocument();
    expect(screen.getAllByText('Nothing in this period.')).toHaveLength(1);
  });

  it('shows a key no option names as it is, and follows the range', async () => {
    const dashboard = {
      count: 1, total: 10, byStatus: {}, totalCompensation: 0, pendingCompensation: 0, currentMonth: 0, previousMonth: 0,
      byCategory: [{ key: 'GADGETS', total: 10, count: 1 }], byRelatedType: [], byCompensationMethod: [], byRelatedTo: [], byPerson: [],
    };
    const api = mockApi({ [`GET ${FIN}/ledger/dashboard`]: { summary: { count: 1, gross: 10, refunds: 0, net: 10, byCategory: [] }, dashboard }, [`GET ${FIN}/expense-options`]: {} });
    renderPage(<ExpenseDashboard title="Expense dashboard" />, { session: admin, definition });
    expect(await screen.findByText('GADGETS')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-12-31' } });
    await screen.findByText('GADGETS');
    expect(api.to(`GET ${FIN}/ledger/dashboard`).at(-1)?.query.get('to')).toBe('2026-12-31');
    await userEvent.click(screen.getByRole('button', { name: 'All time' }));
    await waitFor(() => expect([...api.to(`GET ${FIN}/ledger/dashboard`).at(-1)!.query.keys()]).toEqual(['today']));
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${FIN}/ledger/dashboard`]: { status: 500, body: { error: 'The ledger is down.' } }, [`GET ${FIN}/expense-options`]: {} });
    renderPage(<ExpenseDashboard title="Expense dashboard" />, { session: admin, definition });
    expect(await screen.findByText('The ledger is down.')).toBeInTheDocument();
  });
});

describe('RoundOffs', () => {
  it('lists the round-offs and their total', async () => {
    mockApi({ [`GET ${FIN}/round-offs`]: { count: 1, total: 0.4, rows: [{ id: 'p1', day: '2026-12-02', reference: 'PAY-1', customer: 'Kiran', total: 1180, roundOff: 0.4, status: 'success', method: 'upi' }] } });
    renderPage(<RoundOffs title="Round-offs" />, { session: admin, definition });
    expect(await screen.findByText('PAY-1')).toBeInTheDocument();
    expect(screen.getByText('Payments rounded')).toBeInTheDocument();
  });

  it('filters by words, status and method, and opens the payment', async () => {
    const row = { id: 'p1', day: '2026-12-02', reference: 'PAY-1', customer: 'Kiran', total: 1180, roundOff: 0.4, status: 'success', method: 'upi' };
    const api = mockApi({
      [`GET ${FIN}/round-offs`]: { count: 1, total: 0.4, rows: [row] },
      [`GET ${FIN}/payments/p1`]: { record: record({ reference: 'PAY-1', status: 'success', total: 1180 }, { id: 'p1' }), free: 0, invoices: [], refunds: [], cases: [], asked: [], story: [], progress: noSteps },
    });
    renderPage(<RoundOffs title="Round-offs" />, { session: admin, definition });
    await screen.findByText('PAY-1');
    await userEvent.type(screen.getByLabelText('Payment or customer'), 'kiran');
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(await screen.findByRole('option', { name: 'Refunded' }));
    await userEvent.click(screen.getByLabelText('Method'));
    await userEvent.click(await screen.findByRole('option', { name: 'Card' }));
    await waitFor(() => expect(Object.fromEntries(api.to(`GET ${FIN}/round-offs`).at(-1)!.query)).toMatchObject({ q: 'kiran', status: 'refunded', method: 'card' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Open PAY-1' }));
    const drawer = await screen.findByRole('dialog', { name: 'PAY-1' });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 20_000);

  it('says when nothing was rounded', async () => {
    mockApi({ [`GET ${FIN}/round-offs`]: { count: 0, total: 0, rows: [] } });
    renderPage(<RoundOffs title="Round-offs" />, { session: admin, definition });
    expect(await screen.findByText('No payment was rounded in this period.')).toBeInTheDocument();
  });

  it('shows a dash for a payment with no reference or customer, and follows the range', async () => {
    const api = mockApi({ [`GET ${FIN}/round-offs`]: { count: 1, total: 0.2, rows: [{ id: 'p2', day: '2026-12-03', reference: null, customer: null, total: 99.8, roundOff: 0.2, status: '', method: '' }] } });
    renderPage(<RoundOffs title="Round-offs" />, { session: admin, definition });
    expect(await screen.findAllByText('—')).toHaveLength(3);
    expect(screen.getByRole('button', { name: 'Open the payment' })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-11-01' } });
    await screen.findAllByText('—');
    expect(api.to(`GET ${FIN}/round-offs`).at(-1)?.query.get('from')).toBe('2026-11-01');
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${FIN}/round-offs`]: { status: 500, body: { error: 'Payments are not answering.' } } });
    renderPage(<RoundOffs title="Round-offs" />, { session: admin, definition });
    expect(await screen.findByText('Payments are not answering.')).toBeInTheDocument();
  });
});
