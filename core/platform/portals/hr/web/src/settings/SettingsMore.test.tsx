/** HR settings beyond the main paths: a record left at its defaults, every field edited, failed saves. */
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { HR, admin } from '../fixtures.ts';
import { Settings } from './Settings.tsx';

const SLOW = 30_000;
const line = (n: number) => within(screen.getByRole('group', { name: `Line ${n}` }));
const open = () => renderPage(<Settings title="Settings" />, admin);
const bare = record({ name: 'default' }, { id: 's1', version: 1 });
const pick = async (field: HTMLElement, option: string) => {
  await userEvent.click(field);
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const retype = async (label: string, value: string) => {
  const field = screen.getByLabelText(label);
  await userEvent.clear(field);
  if (value) await userEvent.type(field, value);
};

describe('HR settings, more', () => {
  it('starts from the defaults and saves every field as edited', async () => {
    const api = mockApi({ [`GET ${HR}/settings`]: { settings: bare }, [`PUT ${HR}/settings`]: { settings: bare } });
    open();
    expect(await screen.findByLabelText('Code prefix')).toHaveValue('EMP');
    expect(screen.queryByRole('group', { name: 'Line 1' })).not.toBeInTheDocument();
    expect(screen.getByText('January')).toBeInTheDocument();
    expect(screen.getByText('In the same month')).toBeInTheDocument();

    await retype('Code prefix', '');
    await retype('Digits in the code', '');
    await retype('Next code number', '');
    expect(screen.getByText('The next hire gets EMP-0001.')).toBeInTheDocument();
    await retype('Code prefix', 'hr');
    await retype('Digits in the code', '3');
    await retype('Next code number', '7');
    expect(screen.getByText('The next hire gets HR-007.')).toBeInTheDocument();

    await retype('Notice period (days)', '45');
    await retype('Probation (months)', '3');
    await retype('Working hours a day', '7.5');
    await pick(screen.getByLabelText('Country'), 'United Kingdom');
    await retype('Payroll of a month opens on day', '25');

    await userEvent.click(screen.getByRole('checkbox', { name: 'Sunday' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'A manager’s answer decides leave' }));
    await pick(screen.getByLabelText('Leave year starts in'), 'April');
    await userEvent.type(screen.getByRole('combobox', { name: 'Time zone' }), 'Europe/London');
    await userEvent.click(await screen.findByRole('option', { name: 'Europe/London' }));
    await retype('Start (days before the due day)', '5');
    await retype('Stop (days after the due day)', '0');
    await retype('Leave can be backdated by (days)', '10');
    await retype('Balances tracked from leave year', '2024');
    await pick(screen.getByLabelText('Salary is paid'), 'In the next month');
    await retype('Pay day', '5');
    await retype('Draft the run (days before)', '3');

    await userEvent.click(screen.getByRole('button', { name: 'Add template line' }));
    await userEvent.type(line(1).getByLabelText(/^Name/), 'Basic');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Linked to targets' }));
    await pick(screen.getByLabelText('Kind'), 'Deduction');
    expect(screen.getByRole('checkbox', { name: 'Linked to targets' })).not.toBeChecked();
    await pick(screen.getByLabelText('Kind'), 'Earning');
    await userEvent.type(screen.getByLabelText('Amount'), '25000');

    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${HR}/settings`)[0]!.body).toEqual({
      values: {
        codePrefix: 'HR', codeDigits: 3, nextCode: 7, defaultNoticeDays: 45, probationMonths: 3, hoursPerDay: 7.5, country: 'gb', runFromDay: 25,
        weeklyOffDays: ['sun'], leaveYearStartMonth: '4', backdateDays: 10, trackingStartYear: 2024, payTiming: 'next-month', payDay: 5, draftLeadDays: 3, autoDraft: false, managerDecides: true, emailPayslips: false, payslipAddress: '', payslipContact: '',
        timeZone: 'Europe/London', staffPolicies: [], targetReminders: true, targetRemindBefore: 5, targetRemindAfter: 0,
        salaryTemplate: JSON.stringify([{ label: 'Basic', kind: 'earning', amount: 25000 }]),
      },
    });
  }, SLOW);

  it('keeps a time zone the list does not have, clears it, and shows what the server says about it', async () => {
    const saved = record({ name: 'default', timeZone: 'UTC', targetReminders: false }, { id: 's1' });
    const api = mockApi({
      [`GET ${HR}/settings`]: { settings: saved },
      [`PUT ${HR}/settings`]: { status: 422, body: { error: 'Some values are not valid', fields: { timeZone: 'Use a time zone such as Asia/Kolkata' } } },
    });
    open();
    expect(await screen.findByRole('combobox', { name: 'Time zone' })).toHaveValue('UTC');
    expect(screen.getByLabelText('Start (days before the due day)')).toBeDisabled();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Remind people to report on their targets' }));
    expect(screen.getByLabelText('Stop (days after the due day)')).toBeEnabled();
    await userEvent.click(screen.getByTitle('Clear'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Use a time zone such as Asia/Kolkata')).toBeInTheDocument();
    expect(api.to(`PUT ${HR}/settings`)[0]!.body).toMatchObject({ values: { timeZone: '', targetReminders: true } });
  }, SLOW);

  it('loads template amounts and shows a field error the server puts on the template', async () => {
    const withAmount = record({ name: 'default', salaryTemplate: JSON.stringify([{ label: 'Basic', kind: 'earning', amount: 25000 }]) }, { id: 's1' });
    mockApi({
      [`GET ${HR}/settings`]: { settings: withAmount },
      [`PUT ${HR}/settings`]: { status: 422, body: { error: 'Some values are not valid', fields: { salaryTemplate: 'At most 20 pay lines' } } },
    });
    open();
    expect(await screen.findByLabelText('Amount')).toHaveValue(25000);
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('At most 20 pay lines')).toBeInTheDocument();
    expect(screen.getByText('Some values are not valid')).toBeInTheDocument();
  });

  it('keeps how each template line is worked out, and checks the template as a whole', async () => {
    const lines = [{ label: 'Basic', kind: 'earning', calc: 'percent-of-ctc', amount: 40 }, { label: 'HRA', kind: 'earning', calc: 'percent-of-basic', amount: 50 }];
    const saved = record({ name: 'default', salaryTemplate: JSON.stringify(lines) }, { id: 's1' });
    const api = mockApi({ [`GET ${HR}/settings`]: { settings: saved }, [`PUT ${HR}/settings`]: { settings: saved } });
    open();
    const percent = async (line: number) => (await screen.findAllByLabelText('Percent'))[line]!;
    expect(await percent(0)).toHaveValue(40);
    await userEvent.clear(await percent(1));
    await userEvent.type(await percent(1), '150');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('A percentage is at most 100')).toBeInTheDocument();
    await pick(screen.getAllByLabelText('Worked out as')[1]!, 'Balance of CTC');
    expect(screen.getByLabelText('Amount')).toBeDisabled();
    await userEvent.click(screen.getByRole('button', { name: 'Add template line' }));
    await userEvent.type(line(3).getByLabelText(/^Name/), 'Bonus');
    await pick(screen.getAllByLabelText('Worked out as')[2]!, 'Balance of CTC');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Only one line can take the balance, and it must be an earning')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Remove Line 3' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(JSON.parse((api.to(`PUT ${HR}/settings`)[0]!.body as { values: { salaryTemplate: string } }).values.salaryTemplate)).toEqual([
      { label: 'Basic', kind: 'earning', calc: 'percent-of-ctc', amount: 40 }, { label: 'HRA', kind: 'earning', calc: 'balance', amount: 0 },
    ]);
    await pick(screen.getAllByLabelText('Worked out as')[0]!, '% of basic');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('The first line is the basic: give it an amount or a percentage of the CTC')).toBeInTheDocument();
  }, SLOW);

  it('shows a failed save that names no field', async () => {
    mockApi({ [`GET ${HR}/settings`]: { settings: bare }, [`PUT ${HR}/settings`]: { status: 503, body: { error: 'Settings cannot be saved right now' } } });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings cannot be saved right now')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save settings' })).toBeEnabled();
  });
});
