import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { LogSettings } from './api.ts';
import { API, asMember, asOwner } from './fixtures.ts';
import { Settings } from './Settings.tsx';

const PATH = `${API}/log-settings`;
const saved: LogSettings = {
  levels: { error: { on: true, days: 365 }, warn: { on: true, days: 365 }, info: { on: true, days: 90 }, debug: { on: false, days: 0 } },
  messageDays: 0, messagePrices: [], targets: { errorsPerDay: 20, deliveryRate: 0.95, paymentSuccess: null, blockedPerDay: null },
};
const type = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const save = () => userEvent.click(screen.getByRole('button', { name: 'Save' }));

describe('Settings', () => {
  it('saves what is kept and the targets', async () => {
    const api = mockApi({ [`GET ${PATH}`]: saved, [`PUT ${PATH}`]: saved });
    renderPage(<Settings title="Settings" />, asOwner);
    expect(await screen.findByLabelText('Messages delivered (%)')).toHaveValue(95);
    expect(screen.getByRole('switch', { name: 'Keep debug' })).not.toBeChecked();
    await userEvent.click(screen.getByRole('switch', { name: 'Keep debug' }));
    type('Errors: days kept', '730');
    type('Errors a day', '');
    type('Payments captured (%)', '80');
    await save();
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)[0]?.body).toEqual({
      levels: { error: { on: true, days: 730 }, warn: { on: true, days: 365 }, info: { on: true, days: 90 }, debug: { on: true, days: 0 } },
      messageDays: 0, messagePrices: [], targets: { errorsPerDay: null, deliveryRate: 0.95, paymentSuccess: 0.8, blockedPerDay: null },
    });
    await waitFor(() => expect(api.to(`GET ${PATH}`)).toHaveLength(2));
  });

  it('keeps what a message costs, checked in its row', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { ...saved, messagePrices: [{ channel: 'sms', countryCode: '44', price: 0.0345 }] }, [`PUT ${PATH}`]: saved });
    renderPage(<Settings title="Settings" />, asOwner);
    expect(await screen.findByLabelText('Calling code')).toHaveValue('44');
    await userEvent.click(screen.getByRole('button', { name: 'Add a price' }));
    const [, code] = screen.getAllByLabelText('Calling code');
    fireEvent.change(code!, { target: { value: '+1' } });
    await save();
    expect(await screen.findByText('Only the digits of the calling code, like 44.')).toBeInTheDocument();
    expect(screen.getByText('Use 0 to 10000.')).toBeInTheDocument();
    fireEvent.change(code!, { target: { value: '1' } });
    fireEvent.change(screen.getAllByLabelText(/^One message/)[1]!, { target: { value: '0.5' } });
    await save();
    await waitFor(() => expect(api.to(`PUT ${PATH}`)[0]?.body).toMatchObject({
      messagePrices: [{ channel: 'sms', countryCode: '44', price: 0.0345 }, { channel: 'whatsapp', countryCode: '1', price: 0.5 }],
    }));
  });

  it('a price can be for one kind of WhatsApp message', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { ...saved, messagePrices: [{ channel: 'whatsapp', countryCode: '', category: 'marketing', price: 2 }, { channel: 'sms', countryCode: '', price: 1 }] }, [`PUT ${PATH}`]: saved });
    renderPage(<Settings title="Settings" />, asOwner);
    // Only WhatsApp has kinds.
    expect(await screen.findAllByRole('combobox', { name: 'Kind' })).toHaveLength(1);
    await userEvent.click(screen.getByRole('combobox', { name: 'Kind' }));
    await userEvent.click(screen.getByRole('option', { name: 'Utility' }));
    await save();
    await waitFor(() => expect(api.to(`PUT ${PATH}`)[0]?.body).toMatchObject({ messagePrices: [{ channel: 'whatsapp', category: 'utility', price: 2 }, { channel: 'sms', category: '', price: 1 }] }));
    await userEvent.click(screen.getAllByRole('combobox', { name: 'Channel' })[0]!);
    await userEvent.click(screen.getByRole('option', { name: 'SMS' }));
    expect(screen.queryByRole('combobox', { name: 'Kind' })).not.toBeInTheDocument();
    fireEvent.change(screen.getAllByLabelText('Calling code')[0]!, { target: { value: '1' } });
    await save();
    // The kind of before does not stay on an SMS.
    await waitFor(() => expect(api.to(`PUT ${PATH}`)[1]?.body).toMatchObject({ messagePrices: [{ channel: 'sms', countryCode: '1', category: '', price: 2 }, { channel: 'sms' }] }));
  });

  it('an email has no calling code', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { ...saved, messagePrices: [{ channel: 'email', countryCode: '44', price: 1 }] } });
    renderPage(<Settings title="Settings" />, asOwner);
    await screen.findByLabelText('Calling code');
    await save();
    expect(await screen.findByText('An email has no country. Leave it empty.')).toBeInTheDocument();
    expect(api.to(`PUT ${PATH}`)).toHaveLength(0);
  });

  it('asks before logs go sooner', async () => {
    const api = mockApi({ [`GET ${PATH}`]: saved, [`PUT ${PATH}`]: saved });
    renderPage(<Settings title="Settings" />, asOwner);
    await screen.findByLabelText('Errors a day');
    type('Messages: days kept', '30');
    await save();
    expect(await screen.findByText('Keep logs for less time?')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`PUT ${PATH}`)).toHaveLength(0);
    type('Messages: days kept', '0');
    type('Debug: days kept', '7');
    await save();
    await userEvent.click((await screen.findAllByRole('button', { name: 'Save' })).at(-1)!);
    await waitFor(() => expect(api.to(`PUT ${PATH}`)).toHaveLength(1));
  });

  it('puts what is wrong at its field, and says when the server cannot be reached', async () => {
    const api = mockApi({ [`GET ${PATH}`]: saved, [`PUT ${PATH}`]: { status: 400, body: { error: 'Check the fields.', fields: { 'levels.error': 'At most 3650 days.', 'targets.errorsPerDay': 'Too many.' } } } });
    renderPage(<Settings title="Settings" />, asOwner);
    await screen.findByLabelText('Errors a day');
    await save();
    expect(await screen.findByText('At most 3650 days.')).toBeInTheDocument();
    expect(screen.getByText('Too many.')).toBeInTheDocument();
    api.set(`PUT ${PATH}`, () => { throw new TypeError('No network'); });
    await save();
    await waitFor(() => expect(screen.queryByText('Too many.')).not.toBeInTheDocument());
  });

  it('shows members what is kept without letting them change it', async () => {
    mockApi({ [`GET ${PATH}`]: saved });
    renderPage(<Settings title="Settings" />, asMember);
    expect(await screen.findByText(/owners and admins change these/)).toBeInTheDocument();
    expect(screen.getByLabelText('Errors a day')).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
  });

  it('says when the settings cannot be read', async () => {
    mockApi({ [`GET ${PATH}`]: { status: 500, body: { error: 'Not now' } } });
    renderPage(<Settings title="Settings" />, asOwner);
    expect(await screen.findByText('Not now')).toBeInTheDocument();
  });
});
