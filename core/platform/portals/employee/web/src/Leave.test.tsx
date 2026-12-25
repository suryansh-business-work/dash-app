import { dates, formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { definition, meAnswer, member, ME, profile } from './fixtures.ts';
import { canCancel, comingUp, Leave } from './Leave.tsx';

const today = dates.todayKey();
const later = dates.addDays(today, 10);
const mine = record({ summary: 'Wedding', employee: 'asha@acme.com', leaveType: 'casual', startDate: later, endDate: dates.addDays(later, 1), days: 2, status: 'pending' }, { id: 'l1' });
const routes = (over: Record<string, unknown> = {}) => ({
  [`GET ${ME}`]: meAnswer(),
  [`GET ${ME}/records/leave-requests`]: { items: [mine] },
  [`POST ${ME}/leave/preview`]: { days: 1, dates: [[today, 1]], holidays: [], available: 8, after: 7, problem: null },
  ...over,
});
const page = () => renderPage(<Leave title="Leave" />, { definition, session: member });

describe('Leave', () => {
  it('lets pending and future approved leave be taken back, nothing else', () => {
    const r = (status: string, startDate: string) => record({ status, startDate });
    expect(canCancel(r('pending', '2026-01-01'), '2026-06-01')).toBe(true);
    expect(canCancel(r('approved', '2026-07-01'), '2026-06-01')).toBe(true);
    expect(canCancel(r('approved', '2026-06-01'), '2026-06-01')).toBe(false);
    expect(canCancel(r('rejected', '2026-07-01'), '2026-06-01')).toBe(false);
  });

  it('shows balances and my requests, and no team tab without reports', async () => {
    mockApi(routes());
    page();
    expect(await screen.findByText('Wedding')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'Leave balances' })).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'My team' })).not.toBeInTheDocument();
  });

  it('says so when there are no requests yet', async () => {
    mockApi(routes({ [`GET ${ME}/records/leave-requests`]: { items: [] } }));
    page();
    expect(await screen.findByText('You have not asked for leave yet.')).toBeInTheDocument();
  });

  it('checks the form, previews the days and sends the request', async () => {
    const api = mockApi(routes({ [`POST ${ME}/leave`]: { status: 201, body: { request: mine } } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Ask for leave' }));
    const dialog = screen.getByRole('dialog');
    expect(await within(dialog).findByRole('status')).toHaveTextContent('This costs 1 day. 7 days left after it.');
    // A last day before the first, and no reason.
    fireEvent.change(within(dialog).getByLabelText('To'), { target: { value: dates.addDays(today, -1) } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    expect(await within(dialog).findByText('The last day cannot be before the first day')).toBeInTheDocument();
    expect(within(dialog).getByText('Say why you need the leave')).toBeInTheDocument();
    expect(api.to(`POST ${ME}/leave`)).toHaveLength(0);

    fireEvent.change(within(dialog).getByLabelText('To'), { target: { value: today } });
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Doctor visit');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    await screen.findByText('Wedding');
    expect(api.to(`POST ${ME}/leave`)[0]?.body).toEqual({
      summary: 'Doctor visit', leaveType: 'casual', startDate: today, endDate: today, halfDay: null, handover: '',
    });
    expect(api.to(`POST ${ME}/leave/preview`)[0]?.body).toEqual({ leaveType: 'casual', startDate: today, endDate: today, halfDay: null });
  });

  it('shows what the server refuses', async () => {
    mockApi(routes({ [`POST ${ME}/leave`]: { status: 409, body: { error: `You already have leave on ${today}` } } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Ask for leave' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Errand');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    expect(await within(dialog).findByText(`You already have leave on ${today}`)).toBeInTheDocument();
  });

  it('cancels a pending request', async () => {
    const api = mockApi(routes({ [`POST ${ME}/leave/l1/cancel`]: { request: { ...mine, values: { ...mine.values, status: 'cancelled' } } } }));
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel leave' }));
    await screen.findByText('Wedding');
    expect(api.to(`POST ${ME}/leave/l1/cancel`)).toHaveLength(1);
  });

  it('shows a manager the team tab with their leave', async () => {
    mockApi(routes({
      [`GET ${ME}`]: meAnswer({ reports: 1 }),
      [`GET ${ME}/team`]: {
        members: [{ name: 'Ravi Kumar', email: 'ravi@acme.com', jobTitle: 'Engineer' }],
        leave: [record({ summary: 'Trip', employee: 'ravi@acme.com', employeeName: 'Ravi Kumar', leaveType: 'earned', startDate: later, endDate: later, days: 1, status: 'approved' }, { id: 'l2' })],
      },
    }));
    page();
    await userEvent.click(await screen.findByRole('tab', { name: 'My team' }));
    expect(await screen.findByText('Ravi Kumar, Engineer')).toBeInTheDocument();
    expect(screen.getByText('Trip')).toBeInTheDocument();
  });

  it('hides asking for leave until HR has added the record', async () => {
    mockApi(routes({ [`GET ${ME}`]: meAnswer({ profile: null, balances: null }) }));
    page();
    expect(await screen.findByText('HR has not added your record yet')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Ask for leave' })).not.toBeInTheDocument();
  });
});

/** Holds back the answers to calls whose path ends with `suffix` until the returned functions are called. */
function holdCalls(suffix: string) {
  const real = globalThis.fetch;
  const held: Array<() => void> = [];
  vi.stubGlobal('fetch', (input: string, init?: RequestInit) =>
    input.split('?')[0]!.endsWith(suffix) ? new Promise<Response>((resolve) => held.push(() => resolve(real(input, init)))) : real(input, init));
  return held;
}

const openDialog = async () => {
  await userEvent.click(await screen.findByRole('button', { name: 'Ask for leave' }));
  return screen.getByRole('dialog');
};
const pick = async (dialog: HTMLElement, label: string, option: string) => {
  await userEvent.click(within(dialog).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('Leave, the less common paths', () => {
  it('shows a failed load with a retry', async () => {
    const api = mockApi(routes({ [`GET ${ME}`]: { status: 500, body: { error: 'The server is down.' } } }));
    page();
    expect(await screen.findByText('The server is down.')).toBeInTheDocument();
    api.set(`GET ${ME}`, meAnswer());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Wedding')).toBeInTheDocument();
  });

  it('is read-only once the employment has ended', async () => {
    mockApi(routes({ [`GET ${ME}`]: meAnswer({ profile: { ...profile, values: { ...profile.values, status: 'exited' } }, balances: null }) }));
    page();
    expect(await screen.findByText('Your employment has ended, so you cannot ask for leave.')).toBeInTheDocument();
    expect(screen.getByText('HR has not set up leave types yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Ask for leave' })).not.toBeInTheDocument();
  });

  it('waits for my requests, and shows when they fail to load', async () => {
    const api = mockApi(routes());
    const held = holdCalls('/records/leave-requests');
    page();
    expect(await screen.findByRole('table', { name: 'Leave balances' })).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Loading' })).toBeInTheDocument();
    api.set(`GET ${ME}/records/leave-requests`, { status: 500, body: { error: 'Requests are unavailable.' } });
    held.forEach((release) => release());
    expect(await screen.findByText('Requests are unavailable.')).toBeInTheDocument();
    expect(screen.getByText('You have not asked for leave yet.')).toBeInTheDocument();
  });

  it('shows half days, HR notes, unknown kinds and missing days, and offers Cancel only where it applies', async () => {
    const half = record({ summary: 'Dentist', leaveType: 'study', startDate: later, endDate: later, halfDay: 'second-half', status: 'pending' }, { id: 'l3' });
    const past = record({ summary: 'Holiday trip', leaveType: 'earned', startDate: '2020-01-06', endDate: '2020-01-08', days: 3, status: 'approved', hrNote: 'Enjoy' }, { id: 'l4' });
    const api = mockApi(routes({ [`GET ${ME}/records/leave-requests`]: { items: [half, past] } }));
    page();
    const row = (await screen.findByText('Dentist')).closest('tr')!;
    expect(within(row).getByText(`${formatDate(later)} (second half)`)).toBeInTheDocument();
    expect(within(row).getByText('study')).toBeInTheDocument();
    expect(within(row).getByText('—')).toBeInTheDocument();
    const pastRow = screen.getByText('Holiday trip').closest('tr')!;
    expect(within(pastRow).getByText('HR: Enjoy')).toBeInTheDocument();
    expect(within(pastRow).queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
    await userEvent.click(within(row).getByRole('button', { name: 'Cancel' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(`study, ${formatDate(later)} (second half). HR sees it cancelled.`)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(api.to(`POST ${ME}/leave/l3/cancel`)).toHaveLength(0);
  });

  it('shows the team failing to load, then an empty team with unnamed people', async () => {
    const api = mockApi(routes({ [`GET ${ME}`]: meAnswer({ reports: 1 }), [`GET ${ME}/team`]: { status: 500, body: { error: 'The team is unavailable.' } } }));
    page();
    await userEvent.click(await screen.findByRole('tab', { name: 'My team' }));
    expect(await screen.findByText('The team is unavailable.')).toBeInTheDocument();
    api.set(`GET ${ME}/team`, { members: [], leave: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Nobody reports to you.')).toBeInTheDocument();
    expect(screen.getByText('Nobody in your team has asked for leave.')).toBeInTheDocument();
  });

  it('names a teammate by email when HR has no name', async () => {
    mockApi(routes({
      [`GET ${ME}`]: meAnswer({ reports: 1 }),
      [`GET ${ME}/team`]: {
        members: [{ name: null, email: 'ravi@acme.com', jobTitle: null }],
        leave: [record({ summary: 'Trip', employee: 'ravi@acme.com', leaveType: 'earned', startDate: later, endDate: later, days: 1, status: 'approved' }, { id: 'l2' })],
      },
    }));
    page();
    await userEvent.click(await screen.findByRole('tab', { name: 'My team' }));
    expect(await screen.findByText('ravi@acme.com', { selector: 'p' })).toBeInTheDocument();
    expect(screen.getByRole('cell', { name: 'ravi@acme.com' })).toBeInTheDocument();
  });

  it('offers every kind until HR sets up leave types, with what each has left', async () => {
    mockApi(routes({ [`GET ${ME}`]: meAnswer({ leaveTypes: [] }) }));
    page();
    const dialog = await openDialog();
    expect(within(dialog).getByText('8 days available')).toBeInTheDocument();
    await pick(dialog, 'Leave type', 'Unpaid');
    expect(within(dialog).getByText('Unpaid leave')).toBeInTheDocument();
    await pick(dialog, 'Leave type', 'Sick');
    expect(within(dialog).queryByText(/available|Unpaid leave/)).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('forgets the half day when the leave type has none', async () => {
    const api = mockApi(routes());
    page();
    const dialog = await openDialog();
    await pick(dialog, 'Half day', 'First half');
    await pick(dialog, 'Leave type', 'Unpaid');
    expect(within(dialog).queryByLabelText('Half day')).not.toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${ME}/leave/preview`).at(-1)?.body).toMatchObject({ leaveType: 'unpaid', halfDay: null }));
  }, 30_000);

  it('asks for half a day only on one date and sends the handover notes', async () => {
    const api = mockApi(routes({ [`POST ${ME}/leave`]: { status: 201, body: { request: mine } } }));
    page();
    const dialog = await openDialog();
    await pick(dialog, 'Half day', 'First half');
    await waitFor(() => expect(api.to(`POST ${ME}/leave/preview`).at(-1)?.body).toMatchObject({ halfDay: 'first-half' }));
    await pick(dialog, 'Half day', 'The whole day');
    await waitFor(() => expect(api.to(`POST ${ME}/leave/preview`).at(-1)?.body).toMatchObject({ halfDay: null }));
    await pick(dialog, 'Half day', 'Second half');
    fireEvent.change(within(dialog).getByLabelText('To'), { target: { value: dates.addDays(today, 1) } });
    expect(within(dialog).queryByLabelText('Half day')).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Moving house');
    await userEvent.type(within(dialog).getByLabelText('Handover notes'), 'Ravi covers reviews');
    await waitFor(() => expect(api.to(`POST ${ME}/leave/preview`).at(-1)?.body).toMatchObject({ endDate: dates.addDays(today, 1), halfDay: null }));
    fireEvent.change(within(dialog).getByLabelText('To'), { target: { value: today } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send to HR' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${ME}/leave`)[0]?.body).toMatchObject({ halfDay: 'second-half', handover: 'Ravi covers reviews' });
  }, 30_000);

  it('clears the count for dates the wrong way round, and warns when every date is a day off', async () => {
    const start = dates.addDays(today, 2);
    mockApi(routes({ [`POST ${ME}/leave/preview`]: { days: 0, dates: [], holidays: [{ date: start, name: 'Founders day' }], available: null, after: null, problem: 'Every date you picked is a weekly off or a holiday' } }));
    page();
    const dialog = await openDialog();
    expect(await within(dialog).findByRole('status')).toHaveTextContent(`Every date you picked is a weekly off or a holiday. Holidays inside: Founders day (${formatDate(start)}).`);
    fireEvent.change(within(dialog).getByLabelText('From'), { target: { value: start } });
    await waitFor(() => expect(within(dialog).queryByRole('status')).not.toBeInTheDocument());
  });

  it('says when the days cannot be counted', async () => {
    mockApi(routes({ [`POST ${ME}/leave/preview`]: { status: 422, body: { error: 'That leave type is not active.' } } }));
    page();
    const dialog = await openDialog();
    expect(await within(dialog).findByText('That leave type is not active.')).toBeInTheDocument();
    expect(within(dialog).queryByRole('status')).not.toBeInTheDocument();
  });

  it('ignores a count that arrives after the form is closed', async () => {
    const api = mockApi(routes());
    const held = holdCalls('/leave/preview');
    page();
    for (const answer of [{ days: 1, dates: [], holidays: [] }, { status: 500, body: { error: 'Too late.' } }]) {
      await openDialog();
      await waitFor(() => expect(held).toHaveLength(1));
      await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
      api.set(`POST ${ME}/leave/preview`, answer);
      held.shift()!();
      await waitFor(() => expect(api.to(`POST ${ME}/leave/preview`).length).toBeGreaterThan(0));
    }
    expect(screen.queryByText('Too late.')).not.toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('lets a manager answer a pending request of the team, with a reason to decline', async () => {
    const trip = record({ summary: 'Trip', employee: 'ravi@acme.com', employeeName: 'Ravi Kumar', leaveType: 'casual', startDate: later, endDate: later, days: 1, status: 'pending' }, { id: 'l2' });
    const own = record({ ...trip.values, employeeName: '', summary: 'Own trip' }, { id: 'l3' });
    const answer = { members: [{ name: 'Ravi Kumar', email: 'ravi@acme.com', jobTitle: null }], leave: [trip] };
    const api = mockApi(routes({ [`GET ${ME}`]: meAnswer({ reports: 1 }), [`GET ${ME}/team`]: { ...answer, leave: [trip, own] }, [`POST ${ME}/team/leave/l2/decision`]: { request: trip }, [`POST ${ME}/team/leave/l3/decision`]: { request: own } }));
    page();
    await userEvent.click(await screen.findByRole('tab', { name: /My team/ }));
    await userEvent.click((await screen.findAllByRole('button', { name: 'Decline' }))[0]!);
    let dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Decline leave' }));
    expect(await within(dialog).findByText('Say why you decline it')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Why'), 'Release week');
    const said = { ...trip, values: { ...trip.values, managerDecision: 'declined', managerBy: 'Asha Rao', managerNote: 'Release week' } };
    api.set(`GET ${ME}/team`, { ...answer, leave: [said, own] });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Decline leave' }));
    expect(await screen.findByText('Asha Rao declined it: Release week')).toBeInTheDocument();
    expect(api.to(`POST ${ME}/team/leave/l2/decision`)[0]?.body).toEqual({ decision: 'declined', note: 'Release week' });
    expect(screen.getAllByRole('button', { name: 'Decline' })).toHaveLength(1);

    await userEvent.click(screen.getAllByRole('button', { name: 'Approve' })[1]!);
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getAllByRole('button', { name: 'Approve' })[1]!);
    dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent('ravi@acme.com');
    api.set(`GET ${ME}/team`, { ...answer, leave: [{ ...own, values: { ...own.values, managerDecision: 'approved', managerBy: 'Asha Rao' } }] });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Approve leave' }));
    expect(await screen.findByText('Asha Rao approved it')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
  });

  it('lists what is coming up, soonest first', () => {
    const r = (id: string, startDate: string, status: string) => record({ startDate, endDate: startDate, status }, { id });
    const all = [r('a', '2026-12-20', 'approved'), r('b', '2026-12-10', 'pending'), r('c', '2026-12-01', 'approved'), r('d', '2026-12-12', 'rejected')];
    expect(comingUp(all, '2026-12-05').map((x) => x.id)).toEqual(['b', 'a']);
  });

  it('waits for the team when its tab is opened first', async () => {
    mockApi(routes({ [`GET ${ME}`]: meAnswer({ reports: 1 }), [`GET ${ME}/team`]: { members: [], leave: [] } }));
    const held = holdCalls('/me/team');
    page();
    await userEvent.click(await screen.findByRole('tab', { name: 'My team' }));
    expect(screen.getByRole('progressbar', { name: 'Loading' })).toBeInTheDocument();
    held.forEach((go) => go());
    expect(await screen.findByText('Nobody reports to you.')).toBeInTheDocument();
  });
});
