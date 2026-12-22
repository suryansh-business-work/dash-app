import { dates, formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactElement } from 'react';
import { describe, expect, it } from 'vitest';
import { Announcements, Attendance, attendanceEvents, Checklists, Records } from './care.tsx';
import { definition, member, ME } from './fixtures.ts';
import type { AttendanceMonth, ChecklistPage } from './people.ts';

const page = (ui: ReactElement, path = '/o/acme') => renderPage(ui, { definition, session: member, path });
const dialog = () => within(screen.getByRole('dialog'));

describe('Announcements', () => {
  it('shows the news with its day and writer', async () => {
    const items = [{ id: 'a1', title: 'New office', body: 'We move.\nBring boxes.', date: '2026-12-10', author: 'Meera Iyer', pinned: true, audience: 'everyone', category: 'Event', until: '2026-12-20' }, { id: 'a2', title: 'Thank you', body: '', date: null, author: null, pinned: false, audience: 'employees' }];
    mockApi({ [`GET ${ME}/announcements`]: { items } });
    page(<Announcements title="Announcements" />);
    expect(await screen.findByText(`Event · ${formatDate('2026-12-10')} · Meera Iyer · until ${formatDate('2026-12-20')}`)).toBeInTheDocument();
    expect(screen.getByText(/Bring boxes/)).toBeInTheDocument();
    expect(screen.getAllByText('Pinned')).toHaveLength(1);
  });

  it('says so when there is none', async () => {
    mockApi({ [`GET ${ME}/announcements`]: { items: [] } });
    page(<Announcements title="Announcements" />);
    expect(await screen.findByText('No announcements yet.')).toBeInTheDocument();
  });
});

describe('Documents and benefits', () => {
  it('sorts them, warns about the ones that end and opens the files', async () => {
    const today = dates.todayKey();
    const items = [
      record({ title: 'Contract', area: 'document', kind: 'contract', fileLink: 'https://hr.example.com/x', note: 'Signed' }, { id: 'd1' }),
      record({ title: 'Permit', area: 'document', expiresOn: dates.addDays(today, -1), link: 'https://gov.example.com' }, { id: 'd2' }),
      record({ title: 'Health plan', area: 'benefit', provider: 'Care Co', expiresOn: dates.addDays(today, 5) }, { id: 'd3' }),
      record({ title: 'Life plan', area: 'benefit', expiresOn: dates.addDays(today, 300) }, { id: 'd4' }),
    ];
    mockApi({ [`GET ${ME}/records/documents`]: { items } });
    page(<Records title="Documents and benefits" />);
    expect(await screen.findByText('Contract', { selector: 'h3' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the file of Contract' })).toHaveAttribute('href', `${ME}/documents/d1/file`);
    expect(screen.getByRole('link', { name: 'Open the page of Permit' })).toHaveAttribute('href', 'https://gov.example.com');
    expect(screen.getAllByText('Ended')).toHaveLength(1);
    expect(screen.getAllByText('Ends soon')).toHaveLength(1);
    expect(screen.getByText('You have nothing on loan.')).toBeInTheDocument();
  });

  it('says when a thing was given back', async () => {
    mockApi({ [`GET ${ME}/records/documents`]: { items: [record({ title: 'Laptop', area: 'equipment', issuedOn: '2026-01-05', returnedOn: '2026-11-30' }, { id: 'd5' })] } });
    page(<Records title="Documents and benefits" />);
    expect(await screen.findByText('Given back')).toBeInTheDocument();
    expect(screen.getByText(formatDate('2026-11-30'))).toBeInTheDocument();
  });
});

describe('Joining and leaving', () => {
  const step = { key: 's1', label: 'Sign the contract', owner: 'employee', due: '2026-06-01', done: false, by: null, at: null, note: null };
  const full: ChecklistPage = {
    today: '2026-06-10',
    items: [{
      id: 'c1', title: 'First week', purpose: 'joining', employeeName: 'Asha Rao', baseDate: '2026-06-01', status: 'open', done: 1, total: 4, late: 1,
      steps: [step, { ...step, key: 's2', label: 'Order a laptop', owner: 'it', done: true, note: 'On your desk' }, { ...step, key: 's3', label: 'Say hello', owner: 'manager', due: '2026-06-20' }, { ...step, key: 's4', label: 'Get a badge', owner: 'guard', due: '2026-06-20' }],
    }],
    team: [{ checklist: 'c9', title: 'First week', employeeName: 'Ravi Kumar', key: 'm1', label: 'Plan the first day', due: '2026-06-01', late: true }, { checklist: 'c8', title: 'Goodbye', employeeName: null, key: 'm2', label: 'Plan the handover', due: '2026-06-30', late: false }],
    leaving: { lastDay: '2026-06-30', daysLeft: 20 }, exit: { stage: 'notice', resignedOn: '2026-05-31', lastDay: '2026-06-30' },
    held: ['Laptop', 'Badge'],
  };

  it('ticks my own steps only, and the ones I do for my team', async () => {
    const api = mockApi({ [`GET ${ME}/checklists`]: full, [`POST ${ME}/checklists/c1/steps/s1`]: full, [`POST ${ME}/checklists/c9/steps/m1`]: { status: 409, body: { error: 'Somebody was faster.' } }, [`POST ${ME}/checklists/c8/steps/m2`]: full });
    page(<Checklists title="Joining and leaving" />);
    expect(await screen.findByText(`Your last day is ${formatDate('2026-06-30')} (20 days left). Please give back: Laptop, Badge.`)).toBeInTheDocument();
    expect(screen.getByText('On your desk')).toBeInTheDocument();
    expect(screen.getAllByText('Late')).toHaveLength(1);
    expect(screen.getByText(`guard · due ${formatDate('2026-06-20')}`)).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Say hello' })).toBeDisabled();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Sign the contract' }));
    await waitFor(() => expect(api.to(`GET ${ME}/checklists`)).toHaveLength(2));
    expect(api.to(`POST ${ME}/checklists/c1/steps/s1`)[0]!.body).toEqual({ done: true });

    expect(screen.getByText('Serving notice')).toBeInTheDocument();
    expect(screen.getByText(formatDate('2026-05-31'))).toBeInTheDocument();
    expect(screen.getByText(`For Ravi Kumar · was due ${formatDate('2026-06-01')}`)).toBeInTheDocument();
    expect(screen.getByText(`For Goodbye · due ${formatDate('2026-06-30')}`)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Done: Plan the first day' }));
    expect(await screen.findByText('Somebody was faster.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(api.to(`GET ${ME}/checklists`)).toHaveLength(2);
    await userEvent.click(screen.getByRole('button', { name: 'Done: Plan the handover' }));
    await waitFor(() => expect(api.to(`GET ${ME}/checklists`)).toHaveLength(3));
  });

  it('keeps the tick as it was when it fails, and says when there is nothing', async () => {
    const api = mockApi({ [`GET ${ME}/checklists`]: { ...full, team: [], held: [] }, [`POST ${ME}/checklists/c1/steps/s1`]: { status: 500, body: { error: 'Not now.' } } });
    const { unmount } = page(<Checklists title="Joining and leaving" />);
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Sign the contract' }));
    expect(await screen.findByText('Not now.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Sign the contract' })).not.toBeChecked();
    expect(screen.queryByText('For your team')).not.toBeInTheDocument();
    unmount();
    api.set(`GET ${ME}/checklists`, { today: '2026-06-10', items: [], team: [], leaving: null, held: [], exit: { stage: 'resigned', resignedOn: null, lastDay: null } });
    page(<Checklists title="Joining and leaving" />);
    expect(await screen.findByText('You have no checklist.')).toBeInTheDocument();
    expect(screen.getByText('HR sets it when it approves')).toBeInTheDocument();
  });
});

describe('My attendance', () => {
  const mark = record({ day: '2026-06-09', status: 'present', hours: 8, markedFrom: 'tracker' }, { id: 'm1' });
  const absent = record({ day: '2026-06-08', status: 'absent', markedFrom: 'hr' }, { id: 'm2' });
  const month = (over: Partial<AttendanceMonth> = {}): AttendanceMonth => ({
    month: '2026-06', today: '2026-06-10', marks: [mark, absent], now: null, weeklyOffs: [0, 6], choices: [{ value: 'present', label: 'Present' }, { value: 'remote', label: 'Working remotely' }],
    leave: [{ from: '2026-06-03', to: '2026-06-03', halfDay: 'first-half', leaveType: 'casual' }, { from: '2026-06-04', to: '2026-06-05', halfDay: null, leaveType: null }, { from: '2026-06-11', to: '2026-06-11', halfDay: 'odd', leaveType: 'sick' }],
    holidays: [{ date: '2026-06-15', name: 'Founders’ day', optional: false }], ...over,
  });

  it('puts marks, leave and holidays on the month', () => {
    const names = attendanceEvents(month(), (v) => String(v), (v) => String(v ?? '')).map((e) => `${e.title} ${e.tone}`);
    expect(names).toEqual(['Founders’ day success', 'casual, first half violet', 'Leave violet', 'sick, odd violet', 'present, 8 hours accent', 'absent warning']);
  });

  it('marks today, and changes it', async () => {
    const api = mockApi({ [`GET ${ME}/attendance`]: month(), [`POST ${ME}/attendance`]: {} });
    page(<Attendance title="Attendance" />, '/o/acme/attendance?month=2026-06');
    expect(await screen.findByText('You have not marked today yet.')).toBeInTheDocument();
    expect(api.to(`GET ${ME}/attendance`)[0]!.query.get('month')).toBe('2026-06');
    expect(screen.getByText('Present, 8 hours')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Mark today' }));
    api.set(`GET ${ME}/attendance`, month({ now: record({ status: 'remote', markedFrom: 'employee', note: 'From Pune' }, { id: 'm3' }) }));
    await userEvent.click(dialog().getByRole('combobox', { name: /Today I am/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Working remotely' }));
    await userEvent.type(dialog().getByLabelText('Note'), 'From Pune');
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Working remotely, marked by you.')).toBeInTheDocument();
    expect(api.to(`POST ${ME}/attendance`)[0]!.body).toEqual({ status: 'remote', note: 'From Pune' });
    await userEvent.click(screen.getByRole('button', { name: 'Change today' }));
    expect(dialog().getByLabelText('Note')).toHaveValue('From Pune');
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('leaves HR’s mark alone, and opens this month for a wrong address', async () => {
    const api = mockApi({ [`GET ${ME}/attendance`]: month({ now: record({ status: 'absent', markedFrom: 'hr' }, { id: 'm4' }) }) });
    const { unmount } = page(<Attendance title="Attendance" />, '/o/acme/attendance?month=soon');
    expect(await screen.findByText(/^Absent, marked by HR\. Ask HR/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /today/ })).not.toBeInTheDocument();
    expect(api.to(`GET ${ME}/attendance`)[0]!.query.get('month')).toBe(dates.monthOf(dates.todayKey()));
    unmount();
    // A mark of a source this page does not know, and no choice to start with.
    api.set(`GET ${ME}/attendance`, month({ now: record({ status: '', markedFrom: 'import' }, { id: 'm5' }), choices: [] }));
    page(<Attendance title="Attendance" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change today' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Save' }));
    expect(await dialog().findByText('Choose how you work today.')).toBeInTheDocument();
  });
});
