import { dates } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Profile as ProfileData, Rec } from '../api.ts';
import { HR, M, admin, asha, details, page, ravi, settings } from '../fixtures.ts';
import { People } from './People.tsx';

const PROFILE = `${HR}/employees/e1/profile`;
const future = (() => { const d = new Date(); d.setFullYear(d.getFullYear() + 1); return `${d.getFullYear()}-01-01`; })();
const revision = record({ employee: 'e1', effectiveFrom: future, reason: 'promotion', currency: 'INR', lines: JSON.stringify([{ label: 'Basic', kind: 'earning', amount: 80000 }]) }, { id: 'c2' });
const current = record({ employee: 'e1', effectiveFrom: '2025-01-06', reason: 'hire', currency: 'INR', lines: JSON.stringify([{ label: 'Basic', kind: 'earning', amount: 60000 }]) }, { id: 'c1' });

const profile = (employee: Rec = asha, patch: Partial<ProfileData> = {}): ProfileData => ({
  employee, history: [], compensation: [revision, current], current: { fixed: 60000, variable: 0, deductions: 0, employer: 0, gross: 60000, net: 60000, annualCtc: 720000 },
  balances: { year: 2026, from: '2026-01-01', to: '2026-12-31', balances: [] }, adjustments: [], leave: [], targets: [], lines: [],
  manager: { id: 'e2', name: 'Ravi Kumar' }, reports: [], seats: [], details, ...patch,
});
const routes = (p = profile()) => ({ [`GET ${PROFILE}`]: p, [`GET ${HR}/settings`]: { settings }, [`GET ${M('employees')}`]: page([asha, ravi]) });
const open = () => renderPage(<People title="People" />, { ...admin, path: '/o/acme?employee=e1' });
const action = async (name: string) => userEvent.click(within(await screen.findByLabelText('Actions for Asha Rao')).getByRole('button', { name }));
const dialog = () => screen.getByRole('dialog');
const save = (name = 'Save') => userEvent.click(within(dialog()).getByRole('button', { name }));
const setDate = (el: HTMLElement, value: string) => fireEvent.change(el, { target: { value } });

describe('Employee profile', () => {
  afterEach(() => vi.restoreAllMocks());

  it('shows the record in tabs', async () => {
    mockApi(routes());
    open();
    expect(await screen.findByText('EMP-0001 · Engineer · Tech')).toBeInTheDocument();
    expect(screen.getByText('No one reports to this person.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Job' }));
    expect(screen.getByText('Ravi Kumar')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Pay' }));
    // Amounts follow the viewer's locale (7,20,000 or 720,000).
    expect(screen.getByText(/7,?20,000/)).toBeInTheDocument();
    expect(screen.getByText('Upcoming')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Bank & IDs' }));
    expect(screen.getByText('No bank details recorded.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'History' }));
  });

  it('withdraws an upcoming revision after confirming', async () => {
    const api = mockApi({ ...routes(), [`DELETE ${HR}/compensation/c2`]: { status: 204 } });
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'Pay' }));
    await userEvent.click(screen.getByRole('button', { name: 'Withdraw' }));
    await vi.waitFor(() => expect(api.to(`DELETE ${HR}/compensation/c2`)).toHaveLength(1));
    expect(api.to(`GET ${PROFILE}`).length).toBeGreaterThan(1);
  });

  it('edits personal details', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/employees/e1/personal`]: { employee: asha } });
    open();
    await action('Edit personal details');
    const name = within(dialog()).getByLabelText(/^Name/);
    await userEvent.clear(name);
    await save();
    expect(within(dialog()).getByText('This field is required')).toBeInTheDocument();
    await userEvent.type(name, 'Asha R.');
    await userEvent.type(within(dialog()).getByLabelText('Emergency contact', { selector: 'input, textarea' }), 'Raj 9876543210');
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/personal`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/personal`)[0]!.body).toEqual({ name: 'Asha R.', emergencyContact: 'Raj 9876543210' });
  });

  it('changes the job from a date that is not in the future', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/employees/e1/job`]: { employee: asha } });
    open();
    await action('Change job');
    const title = within(dialog()).getByLabelText(/Job title/);
    await userEvent.clear(title);
    await userEvent.type(title, 'Senior engineer');
    await userEvent.click(within(dialog()).getByLabelText('Reason for the change'));
    await userEvent.click(screen.getByRole('option', { name: 'Promotion' }));
    setDate(within(dialog()).getByLabelText('Effective date'), '2999-01-01');
    await save();
    expect(within(dialog()).getByText('Choose today or an earlier date')).toBeInTheDocument();
    setDate(within(dialog()).getByLabelText('Effective date'), dates.todayKey());
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/job`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/job`)[0]!.body).toEqual({
      jobTitle: 'Senior engineer', department: 'Tech', employmentType: 'full-time', noticePeriodDays: 30, effectiveDate: dates.todayKey(), reason: 'promotion',
    });
  });

  it('revises pay from the salary template when no pay is in force', async () => {
    const api = mockApi({ ...routes(profile(asha, { compensation: [revision] })), [`POST ${HR}/employees/e1/compensation`]: { compensation: current } });
    open();
    await action('Revise pay');
    await save();
    expect(within(dialog()).getAllByText('Enter an amount from 0 to 100000000')).toHaveLength(2);
    const amounts = within(dialog()).getAllByLabelText('Monthly amount');
    await userEvent.type(amounts[0]!, '0');
    await userEvent.type(amounts[1]!, '0');
    await save();
    expect(within(dialog()).getByText('Add at least one earning above zero')).toBeInTheDocument();
    await userEvent.clear(amounts[0]!);
    await userEvent.type(amounts[0]!, '70000');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Remove Pay line 2' }));
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/compensation`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/compensation`)[0]!.body).toEqual({
      effectiveFrom: dates.todayKey(), reason: 'revision', currency: 'INR', lines: [{ label: 'Basic', kind: 'earning', amount: 70000 }],
    });
  });

  it('changes the bank account with a reason', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/employees/e1/bank`]: { employee: asha } });
    open();
    await action('Edit bank details');
    await save();
    expect(within(dialog()).getByText('Enter the name on the account')).toBeInTheDocument();
    expect(within(dialog()).getByText('Say why this changes')).toBeInTheDocument();
    await userEvent.type(within(dialog()).getByLabelText('Account holder name'), 'Asha Rao');
    await userEvent.type(within(dialog()).getByLabelText('Account number'), '123456789012');
    await userEvent.type(within(dialog()).getByLabelText('Bank code'), 'hdfc0001234');
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'New salary account');
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/bank`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/bank`)[0]!.body).toEqual({ accountName: 'Asha Rao', accountNumber: '123456789012', ifsc: 'HDFC0001234', reason: 'New salary account' });
  });

  it('records an exit no earlier than the resignation', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/employees/e1/exit`]: { employee: asha } });
    open();
    await action('Record exit');
    setDate(within(dialog()).getByLabelText('Resignation date'), '2026-12-01');
    setDate(within(dialog()).getByLabelText(/Last working day/), '2026-11-30');
    await save('Record exit');
    expect(within(dialog()).getByText('The last working day cannot be before the resignation date')).toBeInTheDocument();
    setDate(within(dialog()).getByLabelText(/Last working day/), '2026-12-31');
    await save('Record exit');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/exit`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/exit`)[0]!.body).toMatchObject({ exitType: 'resignation', resignationDate: '2026-12-01', exitDate: '2026-12-31' });
  });

  it('cancels an exit for someone on notice', async () => {
    const onNotice = record({ ...asha.values, status: 'on-notice', exitDate: '2026-12-31' }, { id: 'e1' });
    const api = mockApi({ ...routes(profile(onNotice)), [`POST ${HR}/employees/e1/exit/cancel`]: { employee: asha } });
    open();
    expect(await screen.findByText(/Serving notice until/)).toBeInTheDocument();
    await action('Cancel exit');
    await save('Cancel exit');
    expect(within(dialog()).getByText('Say why this changes')).toBeInTheDocument();
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'Stays on');
    await save('Cancel exit');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/exit/cancel`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/exit/cancel`)[0]!.body).toEqual({ reason: 'Stays on' });
  });

  it('rehires someone who left, after their last day', async () => {
    const exited = record({ ...asha.values, status: 'exited', exitDate: '2026-06-30' }, { id: 'e1' });
    const api = mockApi({ ...routes(profile(exited)), [`POST ${HR}/employees/e1/rehire`]: { employee: asha } });
    open();
    await action('Rehire');
    expect(within(screen.getByLabelText('Actions for Asha Rao')).queryByRole('button', { name: 'Change job' })).not.toBeInTheDocument();
    setDate(within(dialog()).getByLabelText(/Date of joining/), '2026-06-30');
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'Coming back');
    await save('Rehire');
    expect(within(dialog()).getByText('The new joining date must be after the last working day')).toBeInTheDocument();
    setDate(within(dialog()).getByLabelText(/Date of joining/), '2026-12-01');
    await save('Rehire');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/rehire`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/rehire`)[0]!.body).toEqual({
      joinDate: '2026-12-01', jobTitle: 'Engineer', department: 'Tech', location: '', managerId: '', employmentType: 'full-time', noticePeriodDays: 30, reason: 'Coming back', restoreAccess: true,
    });
  });

  it('adjusts leave for this employee', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/leave/adjustments`]: { adjustment: {} } });
    open();
    await action('Adjust leave');
    expect(within(dialog()).queryByLabelText('Employee')).not.toBeInTheDocument();
    await userEvent.click(within(dialog()).getByLabelText('Leave type'));
    await userEvent.click(screen.getByRole('option', { name: 'Sick' }));
    await userEvent.type(within(dialog()).getByLabelText('Days'), '2');
    await userEvent.type(within(dialog()).getByLabelText('Reason'), 'Hospital stay');
    await save('Adjust');
    await vi.waitFor(() => expect(api.to(`POST ${HR}/leave/adjustments`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/leave/adjustments`)[0]!.body).toEqual({ employeeId: 'e1', leaveType: 'sick', leaveYear: 2026, days: 2, note: 'Hospital stay' });
  });

  it('shows the masked account and reveals the full number on request', async () => {
    const banked = record({ ...asha.values, bankAccountName: 'Asha Rao', bankAccountMasked: '•••• 9012', ifsc: 'HDFC0001234' }, { id: 'e1' });
    const api = mockApi({ ...routes(profile(banked)), [`POST ${HR}/employees/e1/bank/reveal`]: { accountNumber: '123456789012' } });
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'Bank & IDs' }));
    expect(screen.getByText('•••• 9012')).toBeInTheDocument();
    expect(screen.queryByText('123456789012')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Reveal' }));
    expect(await screen.findByText('123456789012')).toBeInTheDocument();
    expect(api.to(`POST ${HR}/employees/e1/bank/reveal`)).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Hide' }));
    expect(screen.getByText('•••• 9012')).toBeInTheDocument();
  });

  it('shows the error when the profile cannot load', async () => {
    mockApi({ [`GET ${PROFILE}`]: { status: 404, body: { error: 'No such employee' } } });
    open();
    expect(await screen.findByText('No such employee')).toBeInTheDocument();
  });

  it('revises pay from the lines in force, in their currency', async () => {
    const usd = record({ ...current.values, currency: 'USD' }, { id: 'c1' });
    const api = mockApi({ ...routes(profile(asha, { compensation: [revision, usd] })), [`POST ${HR}/employees/e1/compensation`]: { compensation: current } });
    open();
    await action('Revise pay');
    const amount = within(dialog()).getByLabelText('Monthly amount');
    expect(amount).toHaveValue(60000);
    await userEvent.clear(amount);
    await userEvent.type(amount, '65000');
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/compensation`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/compensation`)[0]!.body).toMatchObject({ currency: 'USD', lines: [{ label: 'Basic', kind: 'earning', amount: 65000 }] });
  });

  it('keeps the organization’s currency for pay without one', async () => {
    const old = record({ ...current.values, currency: null }, { id: 'c1' });
    const api = mockApi({ ...routes(profile(asha, { compensation: [old] })), [`POST ${HR}/employees/e1/compensation`]: { compensation: current } });
    open();
    await action('Revise pay');
    await save();
    await vi.waitFor(() => expect(api.to(`POST ${HR}/employees/e1/compensation`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/employees/e1/compensation`)[0]!.body).toMatchObject({ currency: 'INR' });
  });

  it('names the reason of a change and shows its note', async () => {
    const moved = record({ kind: 'job-changed', summary: 'Job changed', reason: 'role-change', note: 'After the review' }, { id: 'h1' });
    mockApi(routes(profile(asha, { history: [moved] })));
    open();
    await userEvent.click(await screen.findByRole('tab', { name: 'History' }));
    const list = screen.getByRole('list', { name: 'History' });
    expect(list).toHaveTextContent('Role change');
    expect(list).toHaveTextContent('After the review');
  });
});
