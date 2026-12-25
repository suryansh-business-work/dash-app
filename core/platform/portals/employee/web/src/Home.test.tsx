import { formatDate, formatMoney } from '@dashapp/platform-ui';
import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { custom } from './custom.tsx';
import { definition, meAnswer, member, ME, profile } from './fixtures.ts';

const Home = custom.overview!;
const HOME = `GET ${ME}/home`;
const quiet = {
  profile, balances: null, unread: 0, notices: [], targets: [], targetsDue: [], payslip: null, upcoming: [], teamWaiting: 0, approvals: 0, news: [], toDo: [], nextHoliday: null,
  claims: { submitted: 0, approved: 0 },
};
const full = {
  ...quiet,
  balances: meAnswer().balances,
  unread: 1,
  notices: [record({ subject: 'Your leave was approved', text: 'HR approved it.', kind: 'leave' }, { id: 'n1' })],
  targets: [record({ title: 'Ten deals', status: 'assigned' }, { id: 't1' }), record({ title: 'Old one', status: 'reviewed' }, { id: 't2' })],
  payslip: record({ month: '2026-11', net: 45000, payOn: '2026-11-30' }, { id: 's1' }),
  upcoming: [record({ leaveType: 'casual', startDate: '2026-12-21', endDate: '2026-12-22', status: 'approved' }, { id: 'l1' })],
  teamWaiting: 1,
  approvals: 2,
  news: [{ id: 'a1', title: 'New office', date: '2026-12-10' }, { id: 'a2', title: 'Thank you', date: null }],
  toDo: [
    { kind: 'step', id: 'c1:s1', title: 'Sign the contract', date: '2026-12-01', late: true }, { kind: 'training', id: 'g1', title: 'Fire safety', date: '2026-12-31', late: false },
    { kind: 'review', id: 'r1', title: 'Year 2026', date: null, late: false }, { kind: 'policy', id: 'p1', title: 'Acceptable use', date: null, late: false },
  ],
  nextHoliday: { date: '2026-12-25', name: 'Christmas', optional: false },
  claims: { submitted: 2, approved: 1 },
};
const page = (session = member) => renderPage(<Home title="Overview" />, { definition, session });

describe('Home', () => {
  it('shows what waits, and the cards of leave, salary, targets and notices', async () => {
    mockApi({ [HOME]: full });
    page();
    expect(await screen.findByRole('heading', { name: 'Hello, Asha Rao' })).toBeInTheDocument();
    expect(screen.getByText('1 leave request of your team waits for you.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Answer' })).toHaveAttribute('href', '/o/acme/leave?selectedtab=team');
    expect(screen.getByText('1 request, claim, review or step of your team waits for you.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'My team' })).toHaveAttribute('href', '/o/acme/team');
    expect(screen.getByRole('link', { name: 'Sign the contract' })).toHaveAttribute('href', '/o/acme/checklists');
    expect(screen.getByText(`Was due ${formatDate('2026-12-01')}`)).toBeInTheDocument();
    expect(screen.getByText(`Due ${formatDate('2026-12-31')}`)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Year 2026' })).toHaveAttribute('href', '/o/acme/reviews');
    expect(screen.getByRole('link', { name: 'Acceptable use' })).toHaveAttribute('href', '/o/acme/policies');
    expect(screen.getByText('New office')).toBeInTheDocument();
    expect(screen.getByText(formatDate('2026-12-10'))).toBeInTheDocument();
    expect(screen.getByText('1 target of this month waits for your report.')).toBeInTheDocument();
    expect(screen.getByText(/2 with Finance, 1 approved and not paid yet/)).toBeInTheDocument();
    expect(screen.getByText('8 days')).toBeInTheDocument();
    expect(screen.getByText(formatMoney(45000))).toBeInTheDocument();
    expect(screen.getByText(`November 2026, pay date ${formatDate('2026-11-30')}`)).toBeInTheDocument();
    expect(screen.getByText('Christmas')).toBeInTheDocument();
    expect(screen.getByText(/^Casual, /)).toBeInTheDocument();
    expect(screen.getByText('Your leave was approved')).toBeInTheDocument();
    expect(screen.getByText('Notices (1 new)')).toBeInTheDocument();
    expect(screen.queryByText('The whole organization')).not.toBeInTheDocument();
  });

  it('says so when there is nothing yet, and counts more than one', async () => {
    const api = mockApi({ [HOME]: quiet });
    const { unmount } = page();
    expect(await screen.findByText('No payslip yet.')).toBeInTheDocument();
    for (const text of ['HR has not set up leave types yet.', 'No holiday or leave ahead.', 'No targets this month.', 'Nothing yet.', 'Nothing to do right now.', 'No announcements yet.']) expect(screen.getByText(text)).toBeInTheDocument();
    unmount();
    const two = [record({ title: 'A', status: 'assigned' }, { id: 'a' }), record({ title: 'B', status: 'assigned' }, { id: 'b' })];
    api.set(HOME, { ...quiet, teamWaiting: 2, approvals: 4, targets: two, payslip: record({ month: '2026-11', net: 1 }, { id: 's' }) });
    page();
    expect(await screen.findByText('2 leave requests of your team wait for you.')).toBeInTheDocument();
    expect(screen.getByText('2 requests, claims, reviews or steps of your team wait for you.')).toBeInTheDocument();
    expect(screen.getByText('2 targets of this month wait for your report.')).toBeInTheDocument();
    expect(screen.getByText('November 2026')).toBeInTheDocument();
  });

  it('names the targets to report on now, stronger once one is late, and how the salary is being paid', async () => {
    const due = { id: 'a', title: 'Ten deals', date: '2026-11-30', late: false };
    const api = mockApi({ [HOME]: { ...full, targetsDue: [due], payslip: record({ month: '2026-11', net: 1, payStatus: 'processing' }, { id: 's' }) } });
    const { unmount } = page();
    expect(await screen.findByText(`Report on your target: Ten deals (due ${formatDate('2026-11-30')}).`)).toBeInTheDocument();
    expect(screen.getByText('Being paid')).toBeInTheDocument();
    expect(screen.queryByText(/of this month waits/)).not.toBeInTheDocument();
    unmount();
    api.set(HOME, { ...full, targetsDue: [{ id: 'b', title: 'Five calls', date: '2026-11-15', late: true }, due] });
    page();
    const text = `Report on your targets: Five calls (was due ${formatDate('2026-11-15')}), Ten deals (due ${formatDate('2026-11-30')}).`;
    expect((await screen.findByText(text)).closest('[role="alert"]')).toHaveClass('MuiAlert-colorError');
  });

  it('shows an admin the organization too, even without a record of their own', async () => {
    const summary = { kpis: [{ id: 'k', label: 'Leave awaiting a decision', value: 4, format: 'number', hint: 'Not decided' }], charts: [] };
    const api = mockApi({ [HOME]: { ...quiet, profile: null }, 'GET /api/o/acme/summary': { status: 500, body: { error: 'No numbers.' } } });
    page(sessionAs('employee', 'admin', 'boss@acme.com'));
    expect(await screen.findByText('HR has not added your record yet')).toBeInTheDocument();
    expect(await screen.findByText('No numbers.')).toBeInTheDocument();
    api.set('GET /api/o/acme/summary', summary);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Leave awaiting a decision')).toBeInTheDocument();
    expect(screen.getByText('4')).toBeInTheDocument();
  });

  it('shows a failed load with a retry', async () => {
    const api = mockApi({ [HOME]: { status: 500, body: { error: 'The server is down.' } } });
    page();
    expect(await screen.findByText('The server is down.')).toBeInTheDocument();
    api.set(HOME, quiet);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('No payslip yet.')).toBeInTheDocument();
  });
});
