import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Profile } from '../api.ts';
import { HR, M, admin, asha, details, directory, member, page, ravi, settings } from '../fixtures.ts';
import { People } from './People.tsx';

const profile = (employee = asha): Profile => ({
  employee, history: [], compensation: [], current: null, balances: null, adjustments: [], leave: [], targets: [], lines: [], manager: null, reports: [], seats: [], details,
});
const open = (path = '/o/acme') => renderPage(<People title="People" />, { ...admin, path });
const setDate = (el: HTMLElement, value: string) => fireEvent.change(el, { target: { value } });
const next = () => userEvent.click(screen.getByRole('button', { name: 'Next' }));
/** From the job to the pay, past the account it asks Admin for. */
const pastAccount = async () => { await next(); await screen.findByRole('checkbox', { name: 'Ask Admin for an account' }); await next(); };

describe('People', () => {
  it('lists employees with their job and status, and opens a profile', async () => {
    mockApi({ [`GET ${HR}/employees`]: directory([asha, ravi]), [`GET ${HR}/employees/e2/profile`]: profile(ravi) });
    open();
    const row = (await screen.findByText('Ravi Kumar')).closest('tr')!;
    expect(within(row).getByText('EMP-0002 · ravi@acme.com')).toBeInTheDocument();
    expect(within(row).getByText('Sales lead')).toBeInTheDocument();
    expect(within(row).getByText('Active')).toBeInTheDocument();
    await userEvent.click(row);
    expect(await screen.findByRole('button', { name: 'All employees' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Ravi Kumar' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'All employees' }));
    expect(await screen.findByRole('table', { name: 'Employees' })).toBeInTheDocument();
  });

  it('searches and filters, and clears the filters', async () => {
    const api = mockApi({ [`GET ${HR}/employees`]: directory([]) });
    open();
    expect(await screen.findByText('No employees yet. Add the first one.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search by name, code, email, title or department'), 'asha');
    await userEvent.click(screen.getByLabelText('Status'));
    await userEvent.click(screen.getByRole('option', { name: 'On notice' }));
    await userEvent.click(screen.getByLabelText('Department'));
    await userEvent.click(screen.getByRole('option', { name: 'Sales' }));
    await userEvent.click(screen.getByLabelText('Employment type'));
    await userEvent.click(screen.getByRole('option', { name: 'Contract' }));
    await vi.waitFor(() => expect(Object.fromEntries(api.to(`GET ${HR}/employees`).at(-1)!.query)).toEqual({ q: 'asha', status: 'on-notice', department: 'Sales', type: 'contract' }));
    expect(await screen.findByText('No employee matches.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(await screen.findByText('No employees yet. Add the first one.')).toBeInTheDocument();
    await vi.waitFor(() => expect([...api.to(`GET ${HR}/employees`).at(-1)!.query]).toEqual([]));
  }, 30_000);

  it('sorts by a column and turns the page, keeping both in the address', async () => {
    const people = directory([asha, ravi], { total: 60 });
    people.items[0]!.manager = { id: 'e2', name: 'Meera Shah' };
    people.items[1]!.employeeCode = null;
    const api = mockApi({ [`GET ${HR}/employees`]: (call: { query: URLSearchParams }) => ({ ...people, page: Number(call.query.get('page') ?? 1) }) });
    open('/o/acme?department=Legal');
    expect(await screen.findByText('Meera Shah')).toBeInTheDocument();
    const last = () => Object.fromEntries(api.to(`GET ${HR}/employees`).at(-1)!.query);
    const column = (name: string) => screen.getByRole('button', { name });
    await userEvent.click(column('Joined'));
    await vi.waitFor(() => expect(last()).toEqual({ department: 'Legal', sort: 'joinDate', dir: 'asc' }));
    await userEvent.click(column('Joined'));
    await vi.waitFor(() => expect(last()).toMatchObject({ dir: 'desc' }));
    await userEvent.click(screen.getByRole('button', { name: /next page/i }));
    await vi.waitFor(() => expect(last()).toEqual({ department: 'Legal', sort: 'joinDate', dir: 'desc', page: '2' }));
    await userEvent.click(column('Joined'));
    await vi.waitFor(() => expect(last()).toEqual({ department: 'Legal', sort: 'joinDate', dir: 'asc' }));
  });

  it('shows load errors', async () => {
    mockApi({ [`GET ${HR}/employees`]: { status: 500, body: { error: 'Employees are unavailable' } } });
    open();
    expect(await screen.findByText('Employees are unavailable')).toBeInTheDocument();
  });

  it('is not for members', () => {
    const api = mockApi({});
    renderPage(<People title="People" />, member);
    expect(screen.getByText(/Only HR managers can open this/)).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});

describe('Hiring', () => {
  const routes = () => ({
    [`GET ${HR}/employees`]: directory([ravi]),
    [`GET ${M('employees')}`]: page([ravi]),
    [`GET ${HR}/settings`]: { settings, nextCode: 'EMP-0003' },
    [`POST ${HR}/hire`]: { status: 201, body: { employee: asha } },
    [`GET ${HR}/employees/e1/profile`]: profile(),
  });

  it('checks each step before moving on', async () => {
    mockApi(routes());
    open('/o/acme?hire=1');
    expect(await screen.findByText('Leave empty to use the next code, EMP-0003.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Employee code'), 'EMP 9');
    await userEvent.type(screen.getByLabelText('Phone'), '12');
    await next();
    expect(screen.getByText('Use letters, digits and dashes')).toBeInTheDocument();
    expect(screen.getByText('This field is required')).toBeInTheDocument();
    expect(screen.getByText('Enter 6 to 15 digits')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Employee code'));
    await userEvent.clear(screen.getByLabelText('Phone'));
    await userEvent.type(screen.getByLabelText(/^Name/), 'Asha Rao');
    await next();

    await userEvent.type(await screen.findByLabelText(/Work email/), 'not-an-email');
    setDate(screen.getByLabelText(/Date of joining/), '2026-12-01');
    setDate(screen.getByLabelText('Probation ends'), '2026-11-01');
    await next();
    expect(screen.getByText('Enter a valid email address')).toBeInTheDocument();
    expect(screen.getByText('This field is required')).toBeInTheDocument();
    expect(screen.getByText('Probation must end on or after the joining date')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Next' })).toBeInTheDocument();
  });

  it('hires with exactly the details entered and opens the new profile', async () => {
    const api = mockApi(routes());
    open('/o/acme?hire=1');
    await userEvent.type(await screen.findByLabelText(/^Name/), 'Asha Rao');
    await userEvent.type(screen.getByLabelText('Personal email'), 'Asha@Mail.com');
    await next();
    await userEvent.type(await screen.findByLabelText(/Work email/), 'asha@acme.com');
    await userEvent.type(screen.getByLabelText(/Job title/), 'Engineer');
    setDate(screen.getByLabelText(/Date of joining/), '2026-12-01');
    await userEvent.click(screen.getByLabelText('Reports to'));
    await userEvent.click(await screen.findByRole('option', { name: /^Ravi Kumar/ }));
    await pastAccount();

    setDate(await screen.findByLabelText(/Effective from/), '2026-11-01');
    await userEvent.click(screen.getByRole('button', { name: 'Apply salary template' }));
    await next();
    expect(await screen.findAllByText('Enter an amount from 0 to 100000000')).toHaveLength(2);
    const amounts = screen.getAllByLabelText('Monthly amount');
    await userEvent.type(amounts[0]!, '50000');
    await userEvent.type(amounts[1]!, '20000');
    await next();
    expect(screen.getByText('Pay cannot start before the joining date')).toBeInTheDocument();
    setDate(screen.getByLabelText(/Effective from/), '2026-12-01');
    await next();

    await userEvent.type(await screen.findByLabelText('Bank code'), 'hdfc0001234');
    await next();
    expect(screen.getByText('Enter the name on the account')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Bank code'));
    await next();

    expect(await screen.findByText('Check the details, then hire.')).toBeInTheDocument();
    expect(screen.getByText('Ravi Kumar')).toBeInTheDocument();
    expect(screen.getByText(/70,000.*gross a month, from 2026-12-01/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Hire employee' }));
    await vi.waitFor(() => expect(api.to(`POST ${HR}/hire`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/hire`)[0]!.body).toEqual({
      name: 'Asha Rao', personalEmail: 'asha@mail.com', email: 'asha@acme.com', jobTitle: 'Engineer', managerId: 'e2', employmentType: 'full-time',
      joinDate: '2026-12-01', noticePeriodDays: 30,
      compensation: {
        effectiveFrom: '2026-12-01', reason: 'hire', currency: 'INR',
        lines: [{ label: 'Basic', kind: 'earning', amount: 50000 }, { label: 'HRA', kind: 'earning', amount: 20000 }],
      },
      account: { role: 'member', portals: ['employee'] },
    });
    expect(await screen.findByRole('heading', { name: 'Asha Rao' })).toBeInTheDocument();
  }, 30_000);

  it('hires without pay, and shows what the server refuses', async () => {
    const api = mockApi({ ...routes(), [`POST ${HR}/hire`]: { status: 409, body: { error: 'Someone already uses this work email' } } });
    open('/o/acme?hire=1');
    await userEvent.type(await screen.findByLabelText(/^Name/), 'Asha Rao');
    await next();
    await userEvent.type(await screen.findByLabelText(/Work email/), 'asha@acme.com');
    await userEvent.type(screen.getByLabelText(/Job title/), 'Engineer');
    setDate(screen.getByLabelText(/Date of joining/), '2026-12-01');
    await pastAccount();
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Add pay now' }));
    await next();
    await next();
    expect(await screen.findByText('No pay yet')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Hire employee' }));
    expect(await screen.findByText('Someone already uses this work email')).toBeInTheDocument();
    expect(api.to(`POST ${HR}/hire`)[0]!.body).not.toHaveProperty('compensation');
  });

  it('cancels back to the list', async () => {
    mockApi(routes());
    open('/o/acme?hire=1');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(await screen.findByRole('button', { name: 'Add employee' })).toBeInTheDocument();
  });

  it('hires a member without a record from their email, and pays from the joining date', async () => {
    const api = mockApi({ ...routes(), [`GET ${HR}/settings`]: { status: 500, body: { error: 'Settings are unavailable' } } });
    open('/o/acme?hire=1&email=nia%40acme.com');
    expect(await screen.findByText('Leave empty to use the next code.')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/^Name/), 'Nia Roy');
    await next();
    expect(await screen.findByLabelText(/Work email/)).toHaveValue('nia@acme.com');
    await userEvent.type(screen.getByLabelText(/Job title/), 'Designer');
    setDate(screen.getByLabelText(/Date of joining/), '2026-12-07');
    await pastAccount();
    expect(await screen.findByLabelText(/Effective from/)).toHaveValue('2026-12-07');
    // A pay date chosen by hand stays when the joining date moves.
    setDate(screen.getByLabelText(/Effective from/), '2026-12-10');
    await userEvent.click(screen.getByRole('button', { name: 'Back' }));
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Ask Admin for an account' }));
    await userEvent.click(screen.getByRole('button', { name: 'Back' }));
    setDate(await screen.findByLabelText(/Date of joining/), '2026-12-08');
    await pastAccount();
    expect(await screen.findByLabelText(/Effective from/)).toHaveValue('2026-12-10');
    await userEvent.type(screen.getByLabelText('Monthly amount'), '40000');
    await next();
    await next();
    await userEvent.click(await screen.findByRole('button', { name: 'Hire employee' }));
    await vi.waitFor(() => expect(api.to(`POST ${HR}/hire`)).toHaveLength(1));
    expect(api.to(`POST ${HR}/hire`)[0]!.body).toMatchObject({ email: 'nia@acme.com', joinDate: '2026-12-08', compensation: { effectiveFrom: '2026-12-10' } });
  }, 30_000);
});
