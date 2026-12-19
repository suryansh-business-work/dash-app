import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { admin, HR, member, settings } from '../fixtures.ts';
import { Reports, type Report, type Rows } from './Reports.tsx';

const reports: Report[] = [{ id: 'employees', name: 'Employees', about: 'Everyone on record', period: true, people: true }, { id: 'balances', name: 'Leave balances', about: 'This leave year', period: false, people: false }];
const some: Rows = { name: 'Employees', head: ['Name', 'Code'], rows: [['Asha Rao', 'EMP-0001'], ['Ravi Kumar', null]], total: 70 };

describe('HR reports', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('narrows a report down and downloads all of it', async () => {
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: () => 'blob:x', revokeObjectURL: vi.fn() }));
    const api = mockApi({ [`GET ${HR}/reports`]: { reports }, [`GET ${HR}/settings`]: { settings }, [`GET ${HR}/reports/employees`]: some, [`GET ${HR}/reports/balances`]: { name: 'Leave balances', head: ['Name'], rows: [], total: 0 } });
    renderPage(<Reports title="Reports" />, admin);
    expect(await screen.findByText('The first 2 of 70 rows. The file has all of them.')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Employees' })).getByText('EMP-0001')).toBeInTheDocument();
    api.set(`GET ${HR}/reports/employees`, { ...some, rows: some.rows.slice(1), total: 1 });
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-01-01' } });
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-12-31' } });
    await userEvent.click(await screen.findByRole('combobox', { name: 'Department' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Tech' }));
    expect(await screen.findByText('1 row')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Download CSV' }));
    const last = () => Object.fromEntries(api.to(`GET ${HR}/reports/employees`).at(-1)!.query);
    await waitFor(() => expect(last()).toEqual({ from: '2026-01-01', to: '2026-12-31', department: 'Tech', format: 'csv' }));

    await userEvent.click(screen.getByRole('combobox', { name: 'Report' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Leave balances' }));
    expect(await screen.findByText('0 rows')).toBeInTheDocument();
    expect(screen.queryByLabelText('From')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Download CSV' })).toBeDisabled();
  }, 40_000);

  it('is only for HR', () => {
    mockApi({});
    renderPage(<Reports title="Reports" />, member);
    expect(screen.getByText(/Only HR managers/)).toBeInTheDocument();
  });
});
