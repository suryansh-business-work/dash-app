/** What the payroll rules add to a run: time worked, tax and its workings, tax-free money, and payslips by email. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { Workings } from '../api.ts';
import { admin, HR } from '../fixtures.ts';
import { Payroll } from './Payroll.tsx';

const SLOW = 40_000;
const RUN = `${HR}/payroll/runs/run1`;
const MAIL = `${RUN}/payslips/email`;
const LATE = { timeout: 10_000 };
const run = (status: string) => record({ month: '2026-12', status }, { id: 'run1' });
const line = (work: Workings, more: object = {}) => record({
  run: 'run1', employeeName: 'Asha Rao', payType: 'Hourly', units: 12.5, gross: 6250, net: 5000, taxable: 6000, tax: 600, issues: ['no-tax-table'], workings: JSON.stringify(work),
  breakdown: JSON.stringify([{ label: 'Hourly', kind: 'earning', amount: 6250, note: '12.5 hours at 500' }, { label: 'Pension', kind: 'deduction', amount: 250, note: '4% of 6,250' }, { label: 'Pension', kind: 'employer', amount: 500, note: '8% of 6,250' }]),
  adjustments: JSON.stringify([{ label: 'Taxi', kind: 'earning', amount: 90, taxFree: true, by: 'hr@acme.com', at: '2026-12-10T09:00:00Z' }]), ...more,
}, { id: 'l1' });
const open = () => renderPage(<Payroll title="Payroll runs" />, { ...admin, path: '/o/acme?run=run1' });
const drawer = () => within(screen.getByRole('dialog', { name: 'Salary of Asha Rao' }));

describe('A salary by the rules', () => {
  it('shows how it was worked out and takes the hours HR enters', async () => {
    const api = mockApi({
      [`GET ${RUN}`]: { run: run('draft'), lines: [line({ basis: 'hour', typed: null, taxYear: 2026, yearIncome: 72000, yearTax: 7200, withheld: 5400, monthsLeft: 4 })] },
      [`POST ${HR}/payroll/lines/l1/units`]: {}, [`POST ${HR}/payroll/lines/l1/adjustments`]: {},
    });
    open();
    await userEvent.click(await screen.findByText('Asha Rao'));
    expect(drawer().getByText('Hourly · 12.5 hours worked · from attendance')).toBeInTheDocument();
    expect(drawer().getByText('· 12.5 hours at 500')).toBeInTheDocument();
    expect(drawer().getByText('· 8% of 6,250')).toBeInTheDocument();
    expect(drawer().getByText(/Taxi.* · tax-free$/)).toBeInTheDocument();
    expect(drawer().getByText('Income, tax year from 2026')).toBeInTheDocument();
    expect(drawer().getByText('No tax table for this year')).toBeInTheDocument();

    await userEvent.click(drawer().getByRole('button', { name: 'Enter time worked' }));
    const time = () => within(screen.getByRole('dialog', { name: 'Time worked by Asha Rao' }));
    await userEvent.type(time().getByLabelText('Hours in this month'), '12.333');
    await userEvent.click(time().getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use at most 2 decimals')).toBeInTheDocument();
    await userEvent.clear(time().getByLabelText('Hours in this month'));
    await userEvent.type(time().getByLabelText('Hours in this month'), '12.25');
    await userEvent.click(time().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${HR}/payroll/lines/l1/units`)[0]?.body).toEqual({ units: 12.25 }));

    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Time worked by Asha Rao' })).not.toBeInTheDocument());
    await userEvent.click(drawer().getByRole('button', { name: 'Add adjustment' }));
    const extra = () => within(screen.getByRole('dialog', { name: 'Add adjustment' }));
    await userEvent.type(extra().getByLabelText('Label'), 'Train');
    await userEvent.type(extra().getByRole('textbox', { name: 'Amount' }), '45');
    await userEvent.click(extra().getByRole('checkbox', { name: 'Paid without tax and deductions' }));
    await userEvent.click(extra().getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(api.to(`POST ${HR}/payroll/lines/l1/adjustments`)[0]?.body).toEqual({ label: 'Train', kind: 'earning', amount: 45, taxFree: true }));
  }, SLOW);

  it('shows days that HR entered, and days still missing', async () => {
    const missing = line({ basis: 'day' }, { units: null, payType: '', issues: ['no-units'] });
    mockApi({ [`GET ${RUN}`]: { run: run('draft'), lines: [line({ basis: 'day', typed: 3 }), { ...missing, id: 'l2', values: { ...missing.values, employeeName: 'Ravi Kumar' } }] } });
    open();
    await userEvent.click(await screen.findByText('Asha Rao'));
    expect(drawer().getByText('Hourly · 12.5 days worked · entered by HR')).toBeInTheDocument();
    expect(drawer().queryByText('Tax of that year')).not.toBeInTheDocument();
    await userEvent.click(drawer().getByRole('button', { name: 'Enter time worked' }));
    const time = within(screen.getByRole('dialog', { name: 'Time worked by Asha Rao' }));
    expect(time.getByLabelText('Days in this month')).toHaveValue(3);
    await userEvent.click(time.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Time worked by Asha Rao' })).not.toBeInTheDocument());
    await userEvent.click(drawer().getByRole('button', { name: 'Close' }));
    await userEvent.click(screen.getByText('Ravi Kumar'));
    expect(await screen.findByText('0 days worked · from attendance')).toBeInTheDocument();
  }, SLOW);
});

describe('Payslips by email', () => {
  const held = { ...line({}, { held: true }), id: 'l3' };
  it('sends the ones that did not go out, then all again', async () => {
    const api = mockApi({
      [`GET ${RUN}`]: { run: run('released'), lines: [line({}), { ...line({}), id: 'l2' }, held] }, [`GET ${MAIL}`]: { lines: { l2: { status: 'failed', error: 'No mailbox', to: 'a@b.co', at: '2026-12-30T10:00:00Z' } } },
      [`POST ${MAIL}`]: { queued: 2, skipped: [], failed: [] },
    });
    open();
    expect(await screen.findByText('Email: not sent')).toBeInTheDocument();
    const ask = async (button: string, title: string, answer: string) => {
      await userEvent.click(await screen.findByRole('button', { name: button }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: title })).getByRole('button', { name: answer }));
    };
    await ask('Email the payslips', 'Email 2 payslips?', 'Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${MAIL}`)).toHaveLength(0);
    const gone = { status: 'sent', error: '', to: 'a@b.co', at: '2026-12-30T10:00:00Z' };
    api.set(`GET ${MAIL}`, { lines: { l1: gone, l2: gone } });
    await ask('Email the payslips', 'Email 2 payslips?', 'Send');
    expect(await screen.findByText('Emails on their way: 2.', undefined, LATE)).toBeInTheDocument();
    await ask('Email the payslips again', 'Send every payslip again?', 'Send');
    await waitFor(() => expect(api.to(`POST ${MAIL}`).map((c) => c.body)).toEqual([{ again: false }, { again: true }]));
  }, SLOW);

  it('asks for a single one, and says when the list of emails is not there', async () => {
    const api = mockApi({ [`GET ${RUN}`]: { run: run('released'), lines: [line({})] }, [`GET ${MAIL}`]: { lines: {} } });
    const { unmount } = open();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Email the payslips' })).toBeEnabled());
    await userEvent.click(screen.getByRole('button', { name: 'Email the payslips' }));
    expect(await screen.findByRole('dialog', { name: 'Email 1 payslip?' })).toBeInTheDocument();
    unmount();
    api.set(`GET ${MAIL}`, { status: 500, body: { error: 'The database is away' } });
    open();
    expect(await screen.findByText(/could not be loaded: The database is away/)).toBeInTheDocument();
  }, SLOW);
});
