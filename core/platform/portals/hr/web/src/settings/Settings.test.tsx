import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { HR, admin, member, settings } from '../fixtures.ts';
import { Settings } from './Settings.tsx';

const line = (n: number) => within(screen.getByRole('group', { name: `Line ${n}` }));
const open = () => renderPage(<Settings title="Settings" />, admin);

describe('HR settings', () => {
  it('loads the saved settings into the form', async () => {
    mockApi({ [`GET ${HR}/settings`]: { settings } });
    open();
    expect(await screen.findByLabelText('Code prefix')).toHaveValue('EMP');
    expect(screen.getByLabelText('Next code number')).toHaveValue(3);
    expect(screen.getByText('The next hire gets EMP-0003.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Company setup' })).toHaveAttribute('href', '/o/acme/company');
    expect(screen.getByRole('checkbox', { name: 'Saturday' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Monday' })).not.toBeChecked();
    expect(line(2).getByLabelText(/^Name/)).toHaveValue('HRA');
  });

  it('saves exactly what the form says', async () => {
    const api = mockApi({ [`GET ${HR}/settings`]: { settings }, [`PUT ${HR}/settings`]: { settings } });
    open();
    const prefix = await screen.findByLabelText('Code prefix');
    await userEvent.clear(prefix);
    await userEvent.type(prefix, 'acm');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Saturday' }));
    await userEvent.click(screen.getByRole('button', { name: 'Remove Line 2' }));
    await userEvent.click(screen.getByRole('button', { name: 'Add template line' }));
    await userEvent.type(line(2).getByLabelText(/^Name/), 'Incentive');
    await userEvent.type(line(2).getByLabelText('Amount'), '5000');
    await userEvent.click(screen.getAllByRole('checkbox', { name: 'Linked to targets' })[1]!);
    await userEvent.click(screen.getByRole('checkbox', { name: 'Security' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Prepare the run automatically' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${HR}/settings`)[0]!.body).toEqual({
      values: {
        codePrefix: 'ACM', codeDigits: 4, nextCode: 3, defaultNoticeDays: 30, probationMonths: 6, hoursPerDay: null, country: '', runFromDay: null,
        weeklyOffDays: ['sun'], leaveYearStartMonth: '1', backdateDays: 30, trackingStartYear: null, payTiming: 'same-month', payDay: 30, draftLeadDays: 5, autoDraft: true, managerDecides: false, emailPayslips: false, payslipAddress: '', payslipContact: '',
        timeZone: '', staffPolicies: ['security'], targetReminders: true, targetRemindBefore: 3, targetRemindAfter: 3,
        salaryTemplate: JSON.stringify([{ label: 'Basic', kind: 'earning', amount: 0 }, { label: 'Incentive', kind: 'earning', amount: 5000, targetLinked: true }]),
      },
    });
  });

  it('shows what is wrong and sends nothing', async () => {
    const api = mockApi({ [`GET ${HR}/settings`]: { settings } });
    open();
    const digits = await screen.findByLabelText('Digits in the code');
    await userEvent.clear(digits);
    await userEvent.type(digits, '12');
    await userEvent.clear(screen.getByLabelText('Pay day'));
    for (const day of ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday']) await userEvent.click(screen.getByRole('checkbox', { name: day }));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Between 2 and 8')).toBeInTheDocument();
    expect(screen.getByText('Choose a day from 1 to 31')).toBeInTheDocument();
    expect(screen.getByText('Keep at least one working day in the week')).toBeInTheDocument();
    expect(api.to(`PUT ${HR}/settings`)).toHaveLength(0);
  });

  it('shows the server’s field errors', async () => {
    mockApi({
      [`GET ${HR}/settings`]: { settings },
      [`PUT ${HR}/settings`]: { status: 422, body: { error: 'Some values are not valid', fields: { codePrefix: '1 to 6 capital letters.' } } },
    });
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('1 to 6 capital letters.')).toBeInTheDocument();
  });

  it('shows a loading error', async () => {
    mockApi({ [`GET ${HR}/settings`]: { status: 500, body: { error: 'Settings are unavailable' } } });
    open();
    expect(await screen.findByText('Settings are unavailable')).toBeInTheDocument();
  });

  it('is not for members', () => {
    const api = mockApi({});
    renderPage(<Settings title="Settings" />, member);
    expect(screen.getByText(/Only HR managers can open this/)).toBeInTheDocument();
    expect(api.calls).toHaveLength(0);
  });
});
