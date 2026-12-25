/** The employee forms beyond the main paths: pay lines, settings left at their defaults, server field errors. */
import { dates } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Profile as ProfileData, Rec } from '../api.ts';
import { HR, M, admin, asha, details, page, ravi, settings } from '../fixtures.ts';
import { People } from './People.tsx';

const SLOW = 30_000;
const bare = record({ name: 'default' }, { id: 's1' });
const profile = (employee: Rec = asha): ProfileData => ({
  employee, history: [], compensation: [], current: null, balances: null, adjustments: [], leave: [], targets: [], lines: [], manager: null, reports: [], seats: [], details,
});
const open = (path = '/o/acme') => renderPage(<People title="People" />, { ...admin, path });
const dialog = () => screen.getByRole('dialog');
const save = (name = 'Save') => userEvent.click(within(dialog()).getByRole('button', { name }));
const action = async (name: string) => userEvent.click(within(await screen.findByLabelText('Actions for Asha Rao')).getByRole('button', { name }));
const pick = async (field: HTMLElement, option: string) => {
  await userEvent.click(field);
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const setDate = (el: HTMLElement, value: string) => fireEvent.change(el, { target: { value } });

describe('People navigation', () => {
  it('opens the hire form from the list and goes back from a profile to the list', async () => {
    mockApi({ [`GET ${M('employees')}`]: page([asha]), [`GET ${HR}/settings`]: { settings, nextCode: 'EMP-0003' }, [`GET ${HR}/employees/e1/profile`]: profile() });
    open('/o/acme?employee=e1');
    await userEvent.click(await screen.findByRole('button', { name: 'All employees' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Add employee' }));
    expect(await screen.findByText('Leave empty to use the next code, EMP-0003.')).toBeInTheDocument();
  });
});

describe('Hiring with settings left at their defaults', () => {
  it('uses free-text department and location, pays in another currency and shows the bank on the review', async () => {
    const api = mockApi({
      [`GET ${M('employees')}`]: page([]), [`GET ${HR}/settings`]: { settings: bare, nextCode: 'EMP-0001' },
      [`POST ${HR}/hire`]: { status: 201, body: { employee: asha } }, [`GET ${HR}/employees/e1/profile`]: profile(),
    });
    open('/o/acme?hire=1');
    expect(await screen.findByText('Leave empty to use the next code, EMP-0001.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Name/), 'Asha Rao');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));

    await userEvent.type(await screen.findByLabelText(/Work email/), 'asha@acme.com');
    await userEvent.type(screen.getByLabelText(/Job title/), 'Engineer');
    await userEvent.type(screen.getByLabelText('Department'), 'Design');
    await userEvent.type(screen.getByLabelText('Work location'), 'Remote');
    setDate(screen.getByLabelText(/Date of joining/), '2026-12-01');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await screen.findByRole('checkbox', { name: 'Ask Admin for an account' });
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));

    expect(await screen.findByLabelText('Currency')).toHaveValue('INR');
    expect(screen.queryByRole('button', { name: 'Apply salary template' })).not.toBeInTheDocument();
    setDate(screen.getByLabelText(/Effective from/), '2026-12-01');
    await userEvent.clear(screen.getByLabelText('Currency'));
    await userEvent.type(screen.getByLabelText('Currency'), 'usd');
    await userEvent.type(screen.getByLabelText('Monthly amount'), '4000');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));

    await userEvent.type(await screen.findByLabelText('Account holder name'), 'Asha Rao');
    await userEvent.type(screen.getByLabelText('Account number'), '123456789012');
    await userEvent.type(screen.getByLabelText('Bank code'), 'hdfc0001234');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));

    expect(await screen.findByText('Asha Rao · HDFC0001234')).toBeInTheDocument();
    expect(screen.getByText('Next in sequence')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Hire employee' }));
    await vi.waitFor(() => expect(api.to(`POST ${HR}/hire`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/hire`)[0]!.body).toMatchObject({
      department: 'Design', location: 'Remote',
      bank: { accountName: 'Asha Rao', accountNumber: '123456789012', ifsc: 'HDFC0001234' },
      compensation: { currency: 'USD', reason: 'hire', lines: [{ label: 'Basic', kind: 'earning', amount: 4000 }] },
    });
  }, SLOW);
});

describe('Hiring a candidate', () => {
  it('takes over what they told us and marks them as hired', async () => {
    const lena = record({ name: 'Lena Park', role: 'Designer', email: 'lena@home.io', phone: '+44 20 7946 0958', stage: 'offer' }, { id: 'c1' });
    const bare = record({ name: 'Tom', stage: 'applied' }, { id: 'c2' });
    const gone = record({ name: 'Old Friend', stage: 'rejected' }, { id: 'c3' });
    const api = mockApi({
      [`GET ${M('employees')}`]: page([]), [`GET ${M('candidates')}`]: page([lena, bare, gone]), [`GET ${HR}/settings`]: { settings, nextCode: 'EMP-0003' },
      [`POST ${HR}/hire`]: { status: 201, body: { employee: asha } }, [`GET ${HR}/employees/e1/profile`]: profile(),
    });
    open('/o/acme?hire=1&email=lena%40acme.com');
    await userEvent.click(await screen.findByLabelText('From a candidate'));
    expect(screen.queryByRole('option', { name: 'Old Friend' })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole('option', { name: 'Lena Park, Designer' }));
    expect(screen.getByLabelText(/^Name/)).toHaveValue('Lena Park');
    expect(screen.getByLabelText('Personal email')).toHaveValue('lena@home.io');
    // Someone who left nothing but a name keeps what is typed; "No candidate" changes nothing.
    await pick(screen.getByLabelText('From a candidate'), 'Tom');
    expect(screen.getByLabelText('Phone')).toHaveValue('+44 20 7946 0958');
    await pick(screen.getByLabelText('From a candidate'), 'No candidate');
    expect(screen.getByLabelText(/^Name/)).toHaveValue('Tom');
    await pick(screen.getByLabelText('From a candidate'), 'Lena Park, Designer');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    expect(await screen.findByLabelText(/Job title/)).toHaveValue('Designer');
    setDate(screen.getByLabelText(/Date of joining/), '2026-12-01');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await screen.findByRole('checkbox', { name: 'Ask Admin for an account' });
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Add pay now' }));
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await screen.findByLabelText('Account holder name');
    await userEvent.click(screen.getByRole('button', { name: 'Next' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Hire employee' }));
    await vi.waitFor(() => expect(api.to(`POST ${HR}/hire`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/hire`)[0]!.body).toMatchObject({ name: 'Lena Park', jobTitle: 'Designer', email: 'lena@acme.com', candidateId: 'c1' });
  }, SLOW);
});

describe('Pay revision lines', () => {
  const template = JSON.stringify([
    { label: 'Basic', kind: 'earning', amount: 40000 },
    { label: 'Pool', kind: 'deduction', amount: 100, targetLinked: true },
  ]);
  const withTemplate = record({ ...settings.values, salaryTemplate: template }, { id: 's1' });

  it('edits each part of a line, links only earnings to targets and adds lines and a note', async () => {
    const api = mockApi({
      [`GET ${M('employees')}`]: page([asha]), [`GET ${HR}/settings`]: { settings: withTemplate }, [`GET ${HR}/employees/e1/profile`]: profile(),
      [`POST ${HR}/employees/e1/compensation`]: { compensation: {} },
    });
    open('/o/acme?employee=e1');
    await action('Revise pay');
    expect(within(dialog()).getAllByLabelText('Monthly amount')[0]).toHaveValue(40000);
    await save();
    expect(within(dialog()).getByText('Only an earning can be linked to targets')).toBeInTheDocument();

    const types = () => within(dialog()).getAllByLabelText('Type');
    await pick(types()[1]!, 'Earning');
    const linked = () => within(dialog()).getAllByRole('checkbox', { name: 'Linked to targets' });
    expect(linked()[1]).toBeChecked();
    await userEvent.click(linked()[1]!);
    expect(linked()[1]).not.toBeChecked();
    await userEvent.click(linked()[1]!);
    await pick(types()[0]!, 'Deduction');
    expect(linked()[0]).toBeDisabled();

    await userEvent.click(within(dialog()).getByRole('button', { name: 'Add pay line' }));
    const labels = within(dialog()).getAllByLabelText('Pay line');
    await userEvent.type(labels[2]!, 'Shift allowance');
    await userEvent.type(within(dialog()).getAllByLabelText('Monthly amount')[2]!, '1500');
    await pick(within(dialog()).getByLabelText('Reason'), 'Promotion');
    await userEvent.type(within(dialog()).getByLabelText('Note'), 'Team lead');
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/compensation`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/compensation`)[0]!.body).toEqual({
      effectiveFrom: dates.todayKey(), reason: 'promotion', currency: 'INR', note: 'Team lead',
      lines: [
        { label: 'Basic', kind: 'deduction', amount: 40000 },
        { label: 'Pool', kind: 'earning', amount: 100, targetLinked: true },
        { label: 'Shift allowance', kind: 'earning', amount: 1500 },
      ],
    });
  }, SLOW);

  it('starts from one empty line when there is no salary template', async () => {
    mockApi({ [`GET ${M('employees')}`]: page([asha]), [`GET ${HR}/settings`]: { settings: bare }, [`GET ${HR}/employees/e1/profile`]: profile() });
    open('/o/acme?employee=e1');
    await action('Revise pay');
    expect(within(dialog()).getAllByLabelText('Monthly amount')).toHaveLength(1);
    expect(within(dialog()).queryByRole('button', { name: 'Apply salary template' })).not.toBeInTheDocument();
  });
});

describe('Profile dialogs', () => {
  const sparse = record({ name: 'Asha Rao', email: 'asha@acme.com', jobTitle: 'Engineer', status: 'active', joinDate: '2025-01-06' }, { id: 'e1' });
  const routes = (employee: Rec = sparse) => ({ [`GET ${M('employees')}`]: page([employee, ravi]), [`GET ${HR}/settings`]: { settings }, [`GET ${HR}/employees/e1/profile`]: profile(employee) });

  it('starts a job change from the defaults and shows the server field errors under the right fields', async () => {
    mockApi({
      ...routes(),
      [`POST ${HR}/employees/e1/job`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { jobTitle: 'That title is retired', effectiveDate: 'That month is closed', managerId: 'This manager has left', note: 'Too long' } } },
    });
    open('/o/acme?employee=e1');
    await action('Change job');
    expect(within(dialog()).getByLabelText('Notice period (days)')).toHaveValue(30);
    expect(within(dialog()).getByText('Full-time')).toBeInTheDocument();
    await save();
    expect(await within(dialog()).findByText('That title is retired')).toBeInTheDocument();
    for (const message of ['That month is closed', 'This manager has left', 'Too long']) expect(within(dialog()).getByText(message)).toBeInTheDocument();
  }, SLOW);

  it('shows the server field errors of a bank change', async () => {
    mockApi({
      ...routes(),
      [`POST ${HR}/employees/e1/bank`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { ifsc: 'No such branch', reason: 'Say more' } } },
    });
    open('/o/acme?employee=e1');
    await action('Edit bank details');
    await userEvent.type(within(dialog()).getByLabelText('Account holder name'), 'Asha Rao');
    await userEvent.type(within(dialog()).getByLabelText('Account number'), '123456789012');
    await userEvent.type(within(dialog()).getByLabelText('Bank code'), 'HDFC0001234');
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'New salary account');
    await save();
    expect(await within(dialog()).findByText('No such branch')).toBeInTheDocument();
    expect(within(dialog()).getByText('Say more')).toBeInTheDocument();
  }, SLOW);

  it('records an exit with no rehire', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/employees/e1/exit`]: { employee: sparse } });
    open('/o/acme?employee=e1');
    await action('Record exit');
    setDate(within(dialog()).getByLabelText(/Last working day/), '2026-12-31');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Reason and follow-up' }));
    await userEvent.click(within(dialog()).getByRole('checkbox', { name: 'Eligible for rehire' }));
    await save('Record exit');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/exit`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/exit`)[0]!.body).toMatchObject({ exitDate: '2026-12-31', eligibleForRehire: false });
  });

  it('rehires someone whose last day is not on record from any date', async () => {
    const exited = record({ ...sparse.values, status: 'exited' }, { id: 'e1' });
    const api = mockApi({ ...routes(exited), [`POST ${HR}/employees/e1/rehire`]: { employee: sparse } });
    open('/o/acme?employee=e1');
    await action('Rehire');
    setDate(within(dialog()).getByLabelText(/Date of joining/), '2020-01-01');
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'Coming back');
    await save('Rehire');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/rehire`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/rehire`)[0]!.body).toEqual({
      joinDate: '2020-01-01', jobTitle: 'Engineer', department: '', location: '', managerId: '', employmentType: 'full-time', noticePeriodDays: 30, reason: 'Coming back', restoreAccess: true,
    });
  });

  it('keeps a note with a job change', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/employees/e1/job`]: { employee: sparse } });
    open('/o/acme?employee=e1');
    await action('Change job');
    await userEvent.type(within(dialog()).getByLabelText('Note (optional)'), 'After the review');
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/job`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/job`)[0]!.body).toMatchObject({ jobTitle: 'Engineer', note: 'After the review' });
  });

  it('fills the last day from the resignation and the notice period until another day is chosen', async () => {
    mockApi(routes(asha));
    open('/o/acme?employee=e1');
    await action('Record exit');
    const resigned = within(dialog()).getByLabelText('Resignation date');
    const last = within(dialog()).getByLabelText(/Last working day/);
    setDate(resigned, '2026-12-01');
    expect(last).toHaveValue('2026-12-31');
    setDate(resigned, '');
    expect(last).toHaveValue('');
    setDate(last, '2027-02-15');
    setDate(resigned, '2026-12-02');
    expect(last).toHaveValue('2027-02-15');
  });

  it('hands a manager’s reports to someone else', async () => {
    const reports = (n: number) => Array.from({ length: n }, (_, i) => ({ id: `r${i}`, name: `Report ${i}` }));
    const api = mockApi({
      ...routes(asha), [`GET ${HR}/employees/e1/profile`]: { ...profile(asha), reports: reports(1) },
      [`POST ${HR}/employees/e1/exit`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { handOverTo: 'Choose someone else who still works here' } } },
    });
    open('/o/acme?employee=e1');
    await action('Record exit');
    expect(within(dialog()).getByText('1 person reports to Asha Rao and moves to this person now.')).toBeInTheDocument();
    setDate(within(dialog()).getByLabelText(/Last working day/), '2026-12-31');
    await save('Record exit');
    expect(within(dialog()).getByText('Choose who they report to next')).toBeInTheDocument();
    await userEvent.click(within(dialog()).getByLabelText('Their reports go to'));
    expect((await screen.findAllByRole('option')).map((o) => o.textContent)).toEqual(['Ravi KumarEMP-0002 · Sales lead']);
    await userEvent.click(screen.getByRole('option'));
    await save('Record exit');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/exit`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/exit`)[0]!.body).toMatchObject({ exitDate: '2026-12-31', handOverTo: 'e2' });
    expect(await within(dialog()).findByText('Choose someone else who still works here')).toBeInTheDocument();
  }, SLOW);

  it('counts several reports', async () => {
    mockApi({ ...routes(asha), [`GET ${HR}/employees/e1/profile`]: { ...profile(asha), reports: [{ id: 'r1', name: 'One' }, { id: 'r2', name: 'Two' }] } });
    open('/o/acme?employee=e1');
    await action('Record exit');
    expect(within(dialog()).getByText('2 people report to Asha Rao and move to this person now.')).toBeInTheDocument();
  });

  it('rehires into the whole job, under their old manager unless that person left', async () => {
    const exited = (manager: string) => record({ ...asha.values, status: 'exited', exitDate: '2026-06-30', manager }, { id: 'e1' });
    const api = mockApi({
      ...routes(exited('e2')),
      [`POST ${HR}/employees/e1/rehire`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { managerId: 'Choose someone else', reason: 'Say more' } } },
    });
    const { unmount } = open('/o/acme?employee=e1');
    await action('Rehire');
    expect(await within(dialog()).findByDisplayValue('Ravi Kumar')).toBeInTheDocument();
    setDate(within(dialog()).getByLabelText(/Date of joining/), '2026-12-01');
    setDate(within(dialog()).getByLabelText('Probation ends'), '2027-03-01');
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'Coming back');
    await save('Rehire');
    expect(await within(dialog()).findByText('Choose someone else')).toBeInTheDocument();
    expect(within(dialog()).getByText('Say more')).toBeInTheDocument();
    expect(api.to(`POST ${HR}/employees/e1/rehire`)[0]!.body).toEqual({
      joinDate: '2026-12-01', jobTitle: 'Engineer', department: 'Tech', location: '', managerId: 'e2', employmentType: 'full-time', probationEndDate: '2027-03-01', noticePeriodDays: 30,
      reason: 'Coming back', restoreAccess: true,
    });
    unmount();
    api.set(`GET ${HR}/employees/e1/profile`, profile(exited('e9')));
    open('/o/acme?employee=e1');
    await action('Rehire');
    setDate(within(dialog()).getByLabelText(/Date of joining/), '2026-12-01');
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'Coming back');
    await save('Rehire');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/rehire`)).toHaveLength(2));
    expect(api.to(`POST ${HR}/employees/e1/rehire`)[1]!.body).toMatchObject({ managerId: '' });
  }, SLOW);
});
