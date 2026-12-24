import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { PayrollPage, Salary } from './api.ts';
import { admin, byStatus, definition, FIN, M, member, toast } from './fixtures.ts';
import { PayrollRunDrawer, skippedText } from './PayrollRun.tsx';
import { Salaries } from './Salaries.tsx';

const log = JSON.stringify([{ at: '2026-12-31T10:00:00Z', by: 'priya@acme.com', action: 'failed', note: 'Account closed' }, { at: '2026-12-31T11:00:00Z', by: 'priya@acme.com', action: 'odd', note: null }]);
const pay = { gross: 1000.1, deductions: 100.05, net: 900.05, employer: 30 };
const salary = (id: string, employee: string, status: string, more: object = {}, amounts = true): Salary => ({ ...record({ employee, status, department: 'Sales', month: '2026-12', run: 'r1', ...more }, { id }), ...(amounts ? { pay } : {}) });
const salaries = [
  salary('s1', 'Asha', 'waiting'), salary('s2', 'Bela', 'failed', { error: 'Account closed', log, attempts: 1, employeeCode: 'E2' }), salary('s3', 'Chand', 'held', { holdReason: 'Notice period' }),
  salary('s4', 'Dev', 'paid', { reference: 'UTR-1', paidAt: '2026-12-31T10:00:00Z' }),
];
const zero = { count: 0, net: 0 };
const totals = { waiting: { count: 1, net: 900.05 }, processing: zero, paid: { count: 1, net: 900.05 }, failed: { count: 1, net: 900.05 }, held: { count: 1, net: 900.05 } };
const run = (values: object = {}) => record({ month: '2026-12', status: 'released', payOn: '2026-12-31', employees: 4, gross: 4000.4, deductions: 400.2, net: 3600.2, employer: 120, approvedBy: 'ravi@acme.com', releasedBy: 'priya@acme.com', releasedAt: '2026-12-30T10:00:00Z', ...values }, { id: 'r1' });
const detail = (over: Partial<PayrollPage> = {}): PayrollPage => ({ run: run(), salaries, totals, money: true, ...over });
const path = `${FIN}/payroll/r1`;
const show = (session = admin) => {
  const props = { onClose: vi.fn(), onAct: vi.fn(), onChange: vi.fn() };
  renderPage(<PayrollRunDrawer id="r1" {...props} />, { session, definition });
  return props;
};
const tick = async (...names: string[]) => {
  for (const name of names) await userEvent.click(await screen.findByRole('checkbox', { name: `Select ${name}` }));
};

describe('PayrollRunDrawer', () => {
  it('shows the run, where every salary stands and the amounts', async () => {
    mockApi({ [`GET ${path}`]: detail() });
    const props = show();
    const table = await screen.findByRole('table', { name: 'Salaries of the run' });
    expect(within(table).getByText('Notice period')).toBeInTheDocument();
    expect(within(table).getByText('Account closed')).toBeInTheDocument();
    expect(within(table).getByText('UTR-1')).toBeInTheDocument();
    expect(within(table).getAllByText('₹900.05')).toHaveLength(4);
    expect(screen.getByText('ravi@acme.com')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Mark the whole run paid' })).not.toBeInTheDocument();
    await userEvent.click(within(table).getByText('Bela'));
    const one = await screen.findByRole('dialog', { name: 'Bela' });
    expect(within(one).getByText('Failed: Account closed')).toBeInTheDocument();
    expect(within(one).getByText('odd')).toBeInTheDocument();
    expect(within(one).getByText('₹1,000.10')).toBeInTheDocument();
    await userEvent.click(within(one).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Bela' })).not.toBeInTheDocument());
    await userEvent.click(within(table).getByText('Chand'));
    expect(within(await screen.findByRole('dialog', { name: 'Chand' })).getByText('Notice period')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Chand' })).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Chand' })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Close' }));
    expect(props.onClose).toHaveBeenCalled();
  }, 20_000);

  it('marks the ticked salaries paid with one bank reference, and names those left out', async () => {
    const api = mockApi({ [`GET ${path}`]: detail(), [`POST ${path}/salaries`]: { done: 1, skipped: [{ id: 's2', employee: 'Bela', why: 'You cannot pay your own salary.' }], completed: false } });
    const props = show();
    await tick('Asha', 'Bela', 'Chand');
    await userEvent.click(screen.getByRole('button', { name: 'Mark paid' }));
    const dialog = await screen.findByRole('dialog', { name: 'Mark as paid: 2 people' });
    expect(within(dialog).getByText(/^₹1,800\.10 in all\./)).toBeInTheDocument();
    expect(within(dialog).getByText('Asha, Bela')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark paid' }));
    expect(await within(dialog).findByText('Enter the bank reference.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Bank reference'), 'UTR-9');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark paid' }));
    await toast('1 person updated. Left out: Bela: You cannot pay your own salary.');
    expect(api.to(`POST ${path}/salaries`)[0]?.body).toEqual({ ids: ['s1', 's2'], outcome: 'paid', reference: 'UTR-9', note: '' });
    expect(props.onChange).toHaveBeenCalled();
    expect(api.to(`GET ${path}`)).toHaveLength(2);
  }, 20_000);

  it('asks why a salary failed or is held, sends one again, and says when none can take the step', async () => {
    const api = mockApi({ [`GET ${path}`]: detail(), [`POST ${path}/salaries`]: { done: 1, skipped: [], completed: false } });
    show();
    await tick('Chand');
    await userEvent.click(screen.getByRole('button', { name: 'Mark failed' }));
    expect(await screen.findByText('None of these can take “Mark failed” where they stand.')).toBeInTheDocument();
    await tick('Chand', 'Asha');
    await userEvent.click(screen.getByRole('button', { name: 'Hold' }));
    let dialog = await screen.findByRole('dialog', { name: 'Hold: 1 person' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Hold' }));
    expect(await within(dialog).findByText('Say why, in at least 3 characters.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Why it is held'), 'Laptop not returned');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Hold' }));
    await toast('1 person updated.');
    expect(api.to(`POST ${path}/salaries`)[0]?.body).toEqual({ ids: ['s1'], outcome: 'hold', reference: '', note: 'Laptop not returned' });
    await userEvent.click(screen.getByRole('button', { name: 'Mark failed' }));
    dialog = await screen.findByRole('dialog', { name: 'Mark as failed: 1 person' });
    expect(within(dialog).getByLabelText('What went wrong')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Mark as failed: 1 person' })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Clear selection' }));
    await tick('Bela');
    await userEvent.click(screen.getByRole('button', { name: 'Sent to the bank' }));
    dialog = await screen.findByRole('dialog', { name: 'Mark as sent to the bank: 1 person' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Sent to the bank' }));
    await toast('1 person updated.');
    expect(api.to(`POST ${path}/salaries`)[1]?.body).toMatchObject({ ids: ['s2'], outcome: 'processing' });
  }, 30_000);

  it('sends many salaries in parts of 200 and keeps the dialog open on a refusal', async () => {
    const many = Array.from({ length: 201 }, (_, i) => salary(`m${i}`, `Person ${String(i).padStart(3, '0')}`, 'waiting', {}, false));
    const api = mockApi({ [`GET ${path}`]: detail({ salaries: many, run: run({ status: 'completed', completedBy: 'priya@acme.com', completedAt: '2026-12-31T10:00:00Z' }) }), [`POST ${path}/salaries`]: { status: 409, body: { error: 'Release the payroll run before paying its salaries.' } } });
    show();
    expect(await screen.findAllByText(/^priya@acme\.com, .*2026/)).toHaveLength(2);
    for (let p = 0; p < 5; p += 1) {
      await userEvent.click(await screen.findByRole('checkbox', { name: 'Select all rows on this page' }));
      const next = screen.getByRole('button', { name: /next page/i });
      if (p < 4) await userEvent.click(next);
    }
    await userEvent.click(screen.getByRole('button', { name: 'Sent to the bank' }));
    const dialog = await screen.findByRole('dialog', { name: 'Mark as sent to the bank: 201 people' });
    expect(within(dialog).getByText(/ and 196 more$/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Sent to the bank' }));
    expect(await within(dialog).findByText('Release the payroll run before paying its salaries.')).toBeInTheDocument();
    api.set(`POST ${path}/salaries`, { done: 100, skipped: [], completed: false });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Sent to the bank' }));
    await toast('200 people updated.');
    expect(api.to(`POST ${path}/salaries`).slice(1).map((c) => (c.body as { ids: string[] }).ids.length)).toEqual([200, 1]);
  }, 60_000);

  it('offers release and sending back while it waits, with a note for who approved it', async () => {
    mockApi({ [`GET ${path}`]: detail({ run: run({ status: 'awaiting-release', approvedBy: 'Priya@acme.com', releasedBy: null, releasedAt: null, payOn: null }) }) });
    const props = show();
    expect(await screen.findByText('You approved this run in HR, so another owner or admin should release it.')).toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Release' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send back' }));
    expect(props.onAct.mock.calls.map((c) => c[1])).toEqual(['release', 'return']);
  });

  it('pays a run without salary lines as a whole', async () => {
    const api = mockApi({ [`GET ${path}`]: detail({ salaries: [], run: run({ employees: null }) }), [`POST ${path}/paid`]: { record: run({ status: 'completed' }) } });
    const props = show();
    expect(await screen.findByText('HR sent no salary lines for this run. It can be marked paid as a whole.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Mark the whole run paid' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Mark payroll for 2026-12 paid' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Mark payroll for 2026-12 paid' })).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Mark the whole run paid' }));
    const dialog = await screen.findByRole('dialog', { name: 'Mark payroll for 2026-12 paid' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark paid' }));
    expect(await within(dialog).findByText('Enter the bank reference.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Bank reference'), ' UTR-ALL ');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mark paid' }));
    await toast('The run is marked paid.');
    expect(api.to(`POST ${path}/paid`)[0]?.body).toEqual({ reference: 'UTR-ALL' });
    expect(props.onChange).toHaveBeenCalled();
  }, 20_000);

  it('shows a member who is paid but not how much, and why a run was sent back', async () => {
    const hidden = { count: 1, net: null };
    mockApi({ [`GET ${path}`]: detail({ money: false, salaries: salaries.map(({ pay: _, ...s }) => s as Salary), totals: { waiting: hidden, processing: hidden, paid: hidden, failed: hidden, held: hidden }, run: run({ status: 'returned', returnedBy: 'priya@acme.com', returnNote: 'Wrong month' }) }) });
    show(member);
    expect(await screen.findByText('Only an owner or admin sees what each person is paid.')).toBeInTheDocument();
    expect(screen.getByText('Sent back by priya@acme.com: Wrong month')).toBeInTheDocument();
    expect(screen.queryByRole('columnheader', { name: 'Net pay' })).not.toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
  });

  it.each([
    ['Wrong bonus', 'HR took this run back: Wrong bonus. It waits here again once HR approves it.'],
    [null, 'HR took this run back. It waits here again once HR approves it.'],
  ])('says that HR took the run back, and offers no release (note: %s)', async (returnNote, words) => {
    mockApi({ [`GET ${path}`]: detail({ run: run({ status: 'withdrawn', returnNote }) }) });
    show();
    expect(await screen.findByText(words)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Release' })).not.toBeInTheDocument();
  });

  it('sorts by what each person is paid, also when one has no amount yet', async () => {
    mockApi({ [`GET ${path}`]: detail({ salaries: [...salaries, salary('s5', 'Esha', 'held', { holdReason: 'No salary set' }, false)] }) });
    show();
    const header = await screen.findByRole('columnheader', { name: /^Net pay/ });
    await userEvent.click(within(header).getByText('Net pay'));
    await waitFor(() => expect(screen.getByRole('columnheader', { name: /^Net pay/ })).toHaveAttribute('aria-sort'));
    expect(screen.getByText('Esha')).toBeInTheDocument();
  });

  it('writes the total count only when the amounts are hidden from the dialog', async () => {
    mockApi({ [`GET ${path}`]: detail({ money: false }) });
    show();
    await tick('Asha');
    await userEvent.click(screen.getByRole('button', { name: 'Mark paid' }));
    expect(within(await screen.findByRole('dialog', { name: 'Mark as paid: 1 person' })).getByText(/^This writes down what happened\./)).toBeInTheDocument();
  });

  it('shows a failed load, and names a salary without a name by its reason', async () => {
    mockApi({ [`GET ${path}`]: { status: 404, body: { error: 'That record no longer exists.' } } });
    show();
    expect(await screen.findByText('That record no longer exists.')).toBeInTheDocument();
    expect(skippedText([{ employee: '', why: 'This salary is not part of the run.' }])).toBe('This salary is not part of the run.');
  });
});

describe('Salaries', () => {
  const list = (items: Salary[]) => ({ items, total: items.length, page: 1, pageSize: 25 });
  const routes = (over: Record<string, unknown> = {}) => ({ [`GET ${M('salaries')}`]: list(salaries), [`GET /api/o/acme/views/finance.salaries`]: { items: [] }, [`GET ${path}`]: detail(), ...over });

  it('lists every salary and opens its run from it', async () => {
    const api = mockApi(routes({ [`POST ${path}/salaries`]: { done: 1, skipped: [], completed: true } }));
    renderPage(<Salaries title="Salary payments" />, { session: admin, definition });
    await userEvent.click(await screen.findByText('Dev'));
    const one = await screen.findByRole('dialog', { name: 'Dev' });
    expect(within(one).getByText('UTR-1')).toBeInTheDocument();
    expect(within(one).getByText('Nothing yet.')).toBeInTheDocument();
    await userEvent.click(within(one).getByRole('button', { name: 'Open the payroll run' }));
    await tick('Chand');
    await userEvent.click(screen.getByRole('button', { name: 'Pay a held one' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Pay after all: 1 person' })).getByRole('button', { name: 'Pay a held one' }));
    await toast('1 person updated.');
    await waitFor(() => expect(api.to(`GET ${M('salaries')}`)).toHaveLength(2));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Payroll for 2026-12' })).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 20_000);

  it('sends a waiting run back from here', async () => {
    const back = `POST ${path}/return`;
    const api = mockApi(routes({ [`GET ${path}`]: detail({ run: run({ status: 'awaiting-release' }) }), [back]: { record: run() } }));
    renderPage(<Salaries title="Salary payments" />, { session: admin, definition });
    const send = async () => {
      await userEvent.click(await screen.findByRole('button', { name: 'Send back' }));
      return screen.findByRole('dialog', { name: 'Send 2026-12 back to HR' });
    };
    await userEvent.click(await screen.findByText('Asha'));
    await userEvent.click(await screen.findByRole('button', { name: 'Open the payroll run' }));
    await userEvent.click(within(await send()).getByRole('button', { name: 'Cancel' }));
    const dialog = await send();
    await userEvent.type(within(dialog).getByLabelText('What HR should fix'), 'Wrong bonus');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send back' }));
    await waitFor(() => expect(api.to(back)).toHaveLength(1));
    expect(api.to(back)[0]?.body).toEqual({ note: 'Wrong bonus' });
  }, 20_000);

  it('shows members a salary without a name or a run, and no run button', async () => {
    const bare = { ...record({ status: 'waiting' }, { id: 's9' }) };
    mockApi(routes({ [`GET ${M('salaries')}`]: list([bare]) }));
    renderPage(<Salaries title="Salary payments" />, { session: member, definition });
    await userEvent.click(await screen.findByText('To pay'));
    const one = await screen.findByRole('dialog', { name: 'Salary' });
    expect(within(one).queryByRole('button', { name: 'Open the payroll run' })).not.toBeInTheDocument();
    await userEvent.click(within(one).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says where salaries come from', async () => {
    mockApi(routes({ [`GET ${M('salaries')}`]: byStatus({}) }));
    renderPage(<Salaries title="Salary payments" />, { session: admin, definition });
    expect(await screen.findByText('No salary yet. They appear when HR approves a payroll run.')).toBeInTheDocument();
  });
});
