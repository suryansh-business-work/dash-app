import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import type { CodeRules } from './deskApi.ts';
import { API, definition, member } from './fixtures.ts';
import { CodeRulesPage } from './Codes.tsx';
import { OtpLogs } from './Logs.tsx';

const admin = sessionAs('communications', 'admin');
const LOGS = `GET ${API}/logs/otp-logs`;
const SEND = `POST ${API}/otp/send`;
const RULES = `${API}/otp/rules`;
const logs = (...items: ReturnType<typeof record>[]) => ({ items, total: items.length, page: 1, pageSize: 25, counts: {} });
const rules: CodeRules = { rules: { length: 6, minutes: 10, wait: 30, tries: 5, resends: 3, perHour: 5, template: '', templateLanguage: '' }, version: 0, updatedBy: null, updatedAt: null };
const open = (session = member) => renderPage(<OtpLogs title="OTP logs" />, { definition, session });
const dialog = async (name: string) => within(await screen.findByRole('dialog', { name }));

beforeEach(() => localStorage.clear());

describe('sending a code', () => {
  it('checks who gets it, sends it and loads the log again', async () => {
    const api = mockApi({ [LOGS]: logs(), [SEND]: { status: 422, body: { error: 'Check the fields.', fields: { identifier: '5 codes went there in the last hour. Try again later' } } } });
    open();
    expect(screen.queryByRole('button', { name: 'Code rules' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send a code' }));
    const form = await dialog('Send a code');
    const phone = form.getByRole('textbox', { name: /Phone number/ });
    await userEvent.type(phone, 'ravi@acme.com');
    await userEvent.click(form.getByRole('button', { name: 'Send' }));
    expect(phone).toHaveAccessibleDescription('Enter one phone number with its country code');
    expect(api.to(SEND)).toHaveLength(0);
    await userEvent.clear(phone);
    await userEvent.type(phone, '+44 7946 095800');
    await userEvent.type(form.getByRole('textbox', { name: /What it is for/ }), 'Confirm your booking');
    await userEvent.click(form.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(phone).toHaveAccessibleDescription('5 codes went there in the last hour. Try again later'));
    api.set(SEND, { record: record({}) });
    const before = api.to(LOGS).length;
    await userEvent.click(form.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('The code is on its way. The log says when it is typed.')).toBeInTheDocument();
    expect(api.to(SEND)[1]!.body).toEqual({ channel: 'sms', identifier: '+44 7946 095800', purpose: 'Confirm your booking' });
    await waitFor(() => expect(api.to(LOGS).length).toBeGreaterThan(before));
  });

  it('asks for an email address or says who can call, and can be left', async () => {
    const api = mockApi({ [LOGS]: logs() });
    open();
    await userEvent.click(screen.getByRole('button', { name: 'Send a code' }));
    const form = await dialog('Send a code');
    await userEvent.click(form.getByRole('combobox', { name: /How/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Phone call' }));
    expect(form.getByText('Only an MSG91 connection reads codes out.')).toBeInTheDocument();
    await userEvent.click(form.getByRole('combobox', { name: /How/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Email' }));
    const email = form.getByRole('textbox', { name: /Email address/ });
    await userEvent.type(email, 'a@x.com, b@x.com');
    await userEvent.click(form.getByRole('button', { name: 'Send' }));
    expect(email).toHaveAccessibleDescription('Enter one valid email address');
    await userEvent.click(form.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(SEND)).toHaveLength(0);
  });
});

describe('the rules of codes', () => {
  it('are changed by admins within their limits', async () => {
    const api = mockApi({ [LOGS]: logs(), [`GET ${RULES}`]: rules, [`PUT ${RULES}`]: { ...rules, version: 1 } });
    open(admin);
    await userEvent.click(screen.getByRole('button', { name: 'Code rules' }));
    const form = await dialog('Code rules');
    expect(form.getByText('These are the usual ones; nobody changed them yet.')).toBeInTheDocument();
    const digits = form.getByRole('textbox', { name: /Digits of a code/ });
    await userEvent.clear(digits);
    await userEvent.type(digits, '3');
    await userEvent.click(form.getByRole('button', { name: 'Save' }));
    expect(digits).toHaveAccessibleDescription('Enter a whole number from 4 to 8.');
    await userEvent.clear(digits);
    await userEvent.type(digits, '8');
    await userEvent.click(form.getByRole('button', { name: 'WhatsApp template' }));
    await userEvent.type(form.getByRole('textbox', { name: /WhatsApp template/ }), 'login_code');
    await userEvent.click(form.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved. Codes sent from now on follow these rules.')).toBeInTheDocument();
    expect(api.to(`PUT ${RULES}`)[0]!.body).toEqual({ version: 0, rules: { ...rules.rules, length: 8, template: 'login_code' } });
    expect(screen.queryByRole('dialog', { name: 'Code rules' })).not.toBeInTheDocument();
  });

  it('say who changed them, and when they cannot be read', async () => {
    const api = mockApi({ [LOGS]: logs(), [`GET ${RULES}`]: { status: 500, body: { error: 'Try again in a minute.' } } });
    open(admin);
    await userEvent.click(screen.getByRole('button', { name: 'Code rules' }));
    expect(await screen.findByText('Try again in a minute.')).toBeInTheDocument();
    api.set(`GET ${RULES}`, { ...rules, version: 2, updatedAt: '2026-12-19T10:00:00Z', updatedBy: 'asha@acme.com' });
    await userEvent.click(screen.getByRole('button', { name: /Try again/ }));
    expect((await dialog('Code rules')).getByText(/Changed .* by asha@acme.com\./)).toBeInTheDocument();
  });
});

describe('the page of the rules', () => {
  const page = (session = member) => renderPage(<CodeRulesPage title="Code rules" />, { definition, session });

  it('shows them to everyone', async () => {
    const api = mockApi({ [`GET ${RULES}`]: { status: 500, body: { error: 'Try again in a minute.' } } });
    page();
    expect(await screen.findByText('Try again in a minute.')).toBeInTheDocument();
    api.set(`GET ${RULES}`, rules);
    await userEvent.click(screen.getByRole('button', { name: /Try again/ }));
    expect(await screen.findByText('None: codes do not go out on WhatsApp')).toBeInTheDocument();
    expect(screen.getByText('Digits of a code').nextSibling).toHaveTextContent('6');
    expect(screen.queryByRole('button', { name: 'Change the rules' })).not.toBeInTheDocument();
  });

  it('lets admins change them and shows the new ones', async () => {
    const api = mockApi({ [`GET ${RULES}`]: rules, [`PUT ${RULES}`]: { ...rules, version: 1 } });
    page(admin);
    await userEvent.click(await screen.findByRole('button', { name: 'Change the rules' }));
    const form = await dialog('Code rules');
    await userEvent.click(form.getByRole('button', { name: 'WhatsApp template' }));
    await userEvent.type(form.getByRole('textbox', { name: /WhatsApp template/ }), 'login_code');
    api.set(`GET ${RULES}`, { ...rules, version: 1, rules: { ...rules.rules, template: 'login_code' } });
    await userEvent.click(form.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('login_code')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${RULES}`)[0]!.body).toEqual({ version: 0, rules: { ...rules.rules, template: 'login_code' } });
  });
});

describe('what became of a code', () => {
  const row = (id: string, values: Record<string, unknown>) => record({ identifier: `+4479460958${id}`, channel: 'sms', purpose: '', ...values }, { id });
  const rows = [
    row('01', { status: 'queued' }),
    row('02', { status: 'sent', page: 'https://integrations.dashapp.cloud/s/tok', smsCount: 1, voiceCount: 1, requestedBy: 'bookings' }),
    row('03', { status: 'verified', verifiedAt: '2026-12-19T10:00:00Z', verifyAttempts: 2 }),
    row('04', { status: 'verified' }), row('05', { status: 'failed', error: 'SMS is stopped' }), row('06', { status: 'failed' }),
    row('07', { status: 'expired', error: 'A newer code was asked for.' }), row('08', { status: 'expired' }),
  ];
  it.each([
    ['01', 'Waiting to be sent.'], ['02', 'Sent. Waiting for the person to type it.'], ['03', /The person typed the right code at/], ['04', 'The person typed the right code.'],
    ['05', 'SMS is stopped'], ['06', 'The code could not be sent.'], ['07', 'A newer code was asked for.'], ['08', 'Nobody typed it in time.'],
  ])('is said in the panel (%s)', async (id, says) => {
    mockApi({ [LOGS]: logs(...rows) });
    open();
    await userEvent.click(await screen.findByRole('row', { name: `Open +4479460958${id}` }));
    const panel = within(await screen.findByRole('dialog'));
    expect(panel.getByRole('alert')).toHaveTextContent(says);
    const link = panel.queryByRole('link', { name: 'Open the page for the code' });
    if (id === '02') {
      expect(link).toHaveAttribute('href', 'https://integrations.dashapp.cloud/s/tok');
      expect(panel.getByText('1 by SMS, 1 by phone call')).toBeInTheDocument();
    } else {
      expect(link).not.toBeInTheDocument();
    }
  });
});
