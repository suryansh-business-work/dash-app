import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { AppSettings, sample, TIME_ZONES } from './AppSettings.tsx';
import { ADMIN, member, owner } from './fixtures.ts';

const PATH = `${ADMIN}/settings/app`;
const stored = record({ name: 'App settings', key: 'default', dateFormat: 'dd/MM/yyyy', timeFormat: 'HH:mm', timeZone: 'Asia/Kolkata', currency: 'INR', weekStart: 'monday', minSignupAge: 18, chatPortals: ['crm'], appsPortals: ['crm', 'hr'] }, { id: 's1', version: 7 });
const page = (session = owner) => renderPage(<AppSettings title="App settings" />, { session });

describe('App settings', () => {
  it('reads formats aloud', () => {
    expect(sample('dd MMM yyyy')).toBe('07 Mar 2026');
    expect(sample('d MMMM yyyy')).toBe('7 March 2026');
    expect(sample('hh:mm a')).toBe('02:05 PM');
    expect(sample('HH:mm:ss')).toBe('14:05:09');
    expect(sample('EEE, dd MMM yyyy')).toBe('Sat, 07 Mar 2026');
  });

  it('refuses a format with digits or markup', async () => {
    mockApi({ [`GET ${PATH}`]: { record: stored } });
    page();
    const date = await screen.findByLabelText('Date format');
    await userEvent.clear(date);
    await userEvent.type(date, 'dd<b>');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Use a date pattern of letters and separators, up to 40 characters')).toBeInTheDocument();
  });

  it('starts from the defaults with every portal on', async () => {
    mockApi({ [`GET ${PATH}`]: { record: null, defaults: { minSignupAge: 18 } } });
    page();
    expect(await screen.findByLabelText('Date format')).toHaveValue('dd MMM yyyy');
    expect(screen.getByText('Reads as 07 Mar 2026')).toBeInTheDocument();
    expect(screen.getByLabelText('Youngest age to sign up')).toHaveValue('18');
    expect(screen.getAllByRole('checkbox', { name: 'Finance' }).every((c) => (c as HTMLInputElement).checked)).toBe(true);
  });

  it('checks the age and the currency', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { record: stored } });
    page();
    const age = await screen.findByLabelText('Youngest age to sign up');
    await userEvent.clear(age);
    await userEvent.type(age, '0');
    await userEvent.clear(screen.getByLabelText('Currency'));
    await userEvent.type(screen.getByLabelText('Currency'), 'rupees');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Enter a whole number between 1 and 120')).toBeInTheDocument();
    expect(screen.getByText('Use a three-letter currency code like INR')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)).toHaveLength(0);
  });

  it('saves the settings at the stored version', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { record: stored }, [`PUT ${PATH}`]: { record: { ...stored, version: 8 } } });
    page();
    const age = await screen.findByLabelText('Youngest age to sign up');
    await userEvent.clear(age);
    await userEvent.type(age, '16');
    await userEvent.clear(screen.getByLabelText('Currency'));
    await userEvent.type(screen.getByLabelText('Currency'), 'usd');
    await userEvent.click(screen.getAllByRole('checkbox', { name: 'HR' })[0]!);
    expect(screen.getByLabelText('Anyone may sign up with a phone number')).not.toBeChecked();
    await userEvent.click(screen.getByLabelText('Anyone may sign up with a phone number'));
    await userEvent.click(screen.getByLabelText('Offer sign-up with Truecaller'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]?.body).toEqual({
      values: {
        name: 'App settings', dateFormat: 'dd/MM/yyyy', timeFormat: 'HH:mm', timeZone: 'Asia/Kolkata', currency: 'USD', weekStart: 'monday',
        minSignupAge: 16, openSignup: true, truecallerSignup: true, chatPortals: ['crm', 'hr'], appsPortals: ['crm', 'hr'], targetMembers: null, targetActive: null,
      },
      version: 7,
    });
  });

  it('keeps the targets of the members dashboard', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { record: { ...stored, values: { ...stored.values, targetMembers: 50, targetActive: 80 } } }, [`PUT ${PATH}`]: { record: stored } });
    page();
    const active = await screen.findByLabelText('Active members, in percent');
    expect(active).toHaveValue('80');
    await userEvent.type(active, '0');
    await userEvent.clear(screen.getByLabelText('Members to reach'));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Enter a whole number from 1 to 100')).toBeInTheDocument();
    await userEvent.type(active, '{Backspace}');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]?.body).toMatchObject({ values: { targetMembers: null, targetActive: 80 } });
  });

  it('shows a failed load and a read-only view', async () => {
    mockApi({ [`GET ${PATH}`]: { status: 500, body: { error: 'Settings are down' } } });
    const { unmount } = page();
    expect(await screen.findByText('Settings are down')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${PATH}`]: { record: stored } });
    page(member);
    expect(await screen.findByLabelText('Currency')).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Save settings' })).not.toBeInTheDocument();
  });
});

describe('App settings, more cases', () => {
  it('reads midnight and morning hours', () => {
    expect(sample('h:mm a', new Date(2026, 0, 1, 0, 30, 0))).toBe('12:30 AM');
    expect(sample('hh a', new Date(2026, 0, 1, 9, 0, 0))).toBe('09 AM');
  });

  it('treats an empty answer as nothing saved and falls back to 18', async () => {
    const api = mockApi({ [`GET ${PATH}`]: null, [`PUT ${PATH}`]: { record: stored } });
    page();
    expect(await screen.findByLabelText('Youngest age to sign up')).toHaveValue('18');
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]?.body).toMatchObject({ version: null });
  });

  it('asks for an age when the field is empty and drops an unticked portal', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { record: stored }, [`PUT ${PATH}`]: { record: stored } });
    page();
    const age = await screen.findByLabelText('Youngest age to sign up');
    await userEvent.clear(age);
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Enter a whole number between 1 and 120')).toBeInTheDocument();
    await userEvent.type(age, '21');
    await userEvent.click(screen.getAllByRole('checkbox', { name: 'CRM' })[0]!);
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect((api.to(`PUT ${PATH}`)[0]?.body as { values: { chatPortals: string[] } }).values.chatPortals).toEqual([]);
  });

  it('finds any time zone by its city', async () => {
    expect(TIME_ZONES.length).toBeGreaterThan(200);
    const api = mockApi({ [`GET ${PATH}`]: { record: stored }, [`PUT ${PATH}`]: { record: stored } });
    page();
    const zone = await screen.findByLabelText('Time zone');
    expect(zone).toHaveValue('Asia/Kolkata');
    await userEvent.clear(zone);
    await userEvent.type(zone, 'nairobi');
    await userEvent.click(await screen.findByRole('option', { name: 'Africa/Nairobi' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]?.body).toMatchObject({ values: { timeZone: 'Africa/Nairobi' } });
  });

  it('shows a refused save with the field errors', async () => {
    mockApi({
      [`GET ${PATH}`]: { record: stored },
      [`PUT ${PATH}`]: { status: 422, body: { error: 'Some fields need attention', fields: { timeZone: 'Unknown time zone' } } },
    });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Some fields need attention')).toBeInTheDocument();
    expect(screen.getByText('Unknown time zone')).toBeInTheDocument();
  });

  it('shows a failed save without field errors', async () => {
    mockApi({ [`GET ${PATH}`]: { record: stored }, [`PUT ${PATH}`]: { status: 500, body: { error: 'Settings are down' } } });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Save settings' }));
    expect(await screen.findByText('Settings are down')).toBeInTheDocument();
    expect(screen.getByLabelText('Date format')).not.toHaveAttribute('aria-invalid', 'true');
  });
});
