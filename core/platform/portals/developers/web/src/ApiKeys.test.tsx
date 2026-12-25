import { checkForm, mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { localToday } from './api.ts';
import { ApiKeys, isExpired } from './ApiKeys.tsx';
import { catalogue, definition, page } from './fixtures.ts';
import { keySchema } from './schemas.ts';

const SCOPES = 'GET /api/o/acme/api/catalogue';
const KEYS = '/api/o/acme/m/api-keys';
const CLIENTS = '/api/o/acme/m/api-clients';
const active = record({ name: 'CI key', client: 'c1', keyPrefix: 'dk_live_3f', scopes: ['read', 'write'], status: 'active', lastUsedAt: '2026-12-10T10:00:00Z' }, { id: 'k1', refs: { client: { id: 'c1', title: 'Billing sync', deleted: false } } });
const SECRET = 'dk_live_0123456789abcdef0123456789abcdef0123456789abcdef';
const owner = sessionAs('developers', 'owner');
const show = (session = owner) => renderPage(<ApiKeys title="API keys" />, { definition, session });

describe('the new-key form rules', () => {
  it('match the server: a name of 1 to 80 characters, an expiry from today', () => {
    const schema = keySchema('2026-12-12');
    expect(checkForm(schema, { name: ' CI ', client: '', scopes: ['read'], expiresOn: '', notes: '', records: {} }).value).toEqual({ name: 'CI', client: null, scopes: ['read'], expiresOn: null, notes: '', records: {} });
    const { errors } = checkForm(schema, { name: 'x'.repeat(81), client: '', scopes: ['read'], expiresOn: '2026-12-11', notes: '', records: {} });
    expect(errors).toEqual({ name: 'Key name must be 80 characters or less', expiresOn: 'Pick today or a later day.' });
    expect(isExpired(record({ status: 'active', expiresOn: '2026-12-11' }), '2026-12-12')).toBe(true);
    expect(isExpired(record({ status: 'active', expiresOn: '2026-12-12' }), '2026-12-12')).toBe(false);
  });
});

describe('API keys', () => {
  it('lists active keys with their prefix, client and scopes', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: page([active]) });
    show();
    expect(await screen.findByText('CI key')).toBeInTheDocument();
    expect(screen.getByText('dk_live_3f…')).toBeInTheDocument();
    expect(screen.getByText('Billing sync')).toBeInTheDocument();
    expect(screen.getByText(/Send events/)).toBeInTheDocument();
    expect(screen.getByText('asha@acme.com')).toBeInTheDocument();
    const lists = () => api.to(`GET ${KEYS}`);
    expect(lists()[0]?.query.get('f.status')).toBe('active');
    await userEvent.click(screen.getByRole('tab', { name: 'All' }));
    await vi.waitFor(() => expect(lists().at(-1)?.query.get('f.status')).toBeNull());
    await userEvent.type(screen.getByRole('searchbox', { name: 'Search' }), 'CI');
    await vi.waitFor(() => expect(lists().at(-1)?.query.get('q')).toBe('CI'));
    await userEvent.click(screen.getByRole('button', { name: 'Last used' }));
    await vi.waitFor(() => expect(lists().at(-1)?.query.get('sort')).toBe('lastUsedAt'));
  });

  it('says so when there are no keys, and shows a failed load', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: page([]) });
    const view = show();
    expect(await screen.findByText('No API keys yet. Create one to call the API.')).toBeInTheDocument();
    view.unmount();
    api.set(`GET ${KEYS}`, { status: 500, body: { error: 'Database down' } });
    show();
    expect(await screen.findByText('Database down')).toBeInTheDocument();
  });

  it('checks the form before creating and shows server field errors', async () => {
    const api = mockApi({ [SCOPES]: catalogue, [`GET ${KEYS}`]: page([]), [`GET ${CLIENTS}`]: page([]), [`POST /api/o/acme/keys`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { client: 'Choose an existing API client.' } } } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Create key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    expect(await within(dialog).findByText('Key name is required')).toBeInTheDocument();
    expect(api.to('POST /api/o/acme/keys')).toHaveLength(0);
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'Deploys');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    expect(await within(dialog).findByText('Choose an existing API client.')).toBeInTheDocument();
  });

  it('creates a key and shows it once with a copy button', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const api = mockApi({
      [SCOPES]: catalogue,
      [`GET ${KEYS}`]: page([]),
      [`GET ${CLIENTS}`]: page([record({ name: 'Billing sync' }, { id: 'c1' })]),
      [`POST /api/o/acme/keys`]: { key: active, secret: SECRET },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Create key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Name/), ' CI key ');
    await userEvent.click(await within(dialog).findByLabelText('Send events'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Limits and access' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: /API client/ }));
    await userEvent.click(await screen.findByRole('option', { name: 'Billing sync' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    const reveal = await screen.findByRole('dialog', { name: 'Key created' });
    expect(api.to('POST /api/o/acme/keys')[0]?.body).toEqual({ name: 'CI key', client: 'c1', scopes: ['write'], expiresOn: null, notes: '', records: {} });
    expect(within(reveal).getByDisplayValue(SECRET)).toBeInTheDocument();
    expect(within(reveal).getByText('Copy this key now. It will not be shown again.')).toBeInTheDocument();
    await userEvent.click(within(reveal).getByRole('button', { name: 'Copy key' }));
    expect(writeText).toHaveBeenCalledWith(SECRET);
    expect(await within(reveal).findByText('Copied to the clipboard.')).toBeInTheDocument();
    await userEvent.click(within(reveal).getByRole('button', { name: 'Done' }));
    expect(screen.queryByDisplayValue(SECRET)).not.toBeInTheDocument();
  });

  it('sends the expiry and notes, and says when the key cannot be copied', async () => {
    const writeText = vi.fn().mockRejectedValue(new Error('denied'));
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const api = mockApi({ [SCOPES]: catalogue, [`GET ${KEYS}`]: page([]), [`GET ${CLIENTS}`]: { status: 500, body: { error: 'down' } }, [`POST /api/o/acme/keys`]: { key: active, secret: SECRET } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Create key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'Nightly');
    await userEvent.type(within(dialog).getByLabelText('Expires'), '2999-01-31');
    await userEvent.type(within(dialog).getByLabelText('Notes'), 'For the nightly export');
    await userEvent.click(await within(dialog).findByLabelText('Send events'));
    await userEvent.click(within(dialog).getByLabelText('Send events'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    const reveal = await screen.findByRole('dialog', { name: 'Key created' });
    expect(api.to('POST /api/o/acme/keys')[0]?.body).toEqual({ name: 'Nightly', client: null, scopes: [], expiresOn: '2999-01-31', notes: 'For the nightly export', records: {} });
    await userEvent.click(within(reveal).getByRole('button', { name: 'Copy key' }));
    expect(await within(reveal).findByText('Could not copy. Select the key and copy it yourself.')).toBeInTheDocument();
    expect(within(reveal).queryByText('Copied to the clipboard.')).not.toBeInTheDocument();
  });

  it('shows revoked keys without actions, and says when there are none', async () => {
    const revoked = record({ name: 'Old CI', keyPrefix: 'dk_live_9z', scopes: [], status: 'revoked' }, { id: 'k3' });
    const api = mockApi({ [`GET ${KEYS}`]: (call: { query: URLSearchParams }) => page(call.query.get('f.status') === 'revoked' ? [] : [revoked]) });
    show();
    expect(await screen.findByText('Old CI')).toBeInTheDocument();
    expect(screen.getByText('Revoked', { selector: '.MuiChip-label' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Rotate' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Revoked' }));
    expect(await screen.findByText('No revoked keys.')).toBeInTheDocument();
    expect(api.to(`GET ${KEYS}`).at(-1)?.query.get('f.status')).toBe('revoked');
  });

  it('shows a scopes error from the server, and closes the form on Cancel', async () => {
    mockApi({ [SCOPES]: catalogue, [`GET ${KEYS}`]: page([]), [`GET ${CLIENTS}`]: page([]), [`POST /api/o/acme/keys`]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { scopes: 'Pick scopes your plan allows.' } } } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Create key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'Deploys');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    expect(await within(dialog).findByText('Pick scopes your plan allows.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('closes the confirm without doing anything on Cancel', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: page([active]) });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
    expect(screen.getByRole('dialog', { name: /Revoke “CI key”\?/ })).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.calls.filter((c) => c.method === 'POST')).toHaveLength(0);
  });

  it('rotates a key after asking and shows the new key', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: page([active]), [`POST /api/o/acme/keys/k1/rotate`]: { key: active, secret: SECRET, previous: active } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Rotate' }));
    const confirm = screen.getByRole('dialog');
    expect(within(confirm).getByText(/The old key stops working at once/)).toBeInTheDocument();
    await userEvent.click(within(confirm).getByRole('button', { name: 'Rotate key' }));
    expect(await screen.findByRole('dialog', { name: 'Key rotated' })).toBeInTheDocument();
    expect(api.to('POST /api/o/acme/keys/k1/rotate')).toHaveLength(1);
    expect(screen.getByDisplayValue(SECRET)).toBeInTheDocument();
  });

  it('revokes a key after asking, and keeps the dialog open when it fails', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: page([active]), [`POST /api/o/acme/keys/k1/revoke`]: { status: 404, body: { error: 'API key not found or already revoked' } } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
    const confirm = screen.getByRole('dialog');
    await userEvent.click(within(confirm).getByRole('button', { name: 'Revoke key' }));
    expect(await within(confirm).findByText('API key not found or already revoked')).toBeInTheDocument();
    api.set(`POST /api/o/acme/keys/k1/revoke`, { key: { ...active, values: { ...active.values, status: 'revoked' } } });
    await userEvent.click(within(confirm).getByRole('button', { name: 'Revoke key' }));
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`GET ${KEYS}`).length).toBeGreaterThan(1);
  });

  it('lets members look but not manage keys, and marks expired keys', async () => {
    mockApi({ [`GET ${KEYS}`]: page([record({ name: 'Old', keyPrefix: 'dk_live_aa', status: 'active', expiresOn: '2001-01-01' }, { id: 'k2' })]) });
    show(sessionAs('developers', 'member'));
    expect(await screen.findByText('Old')).toBeInTheDocument();
    expect(screen.getByText('Expired')).toBeInTheDocument();
    expect(screen.getByText("Only the organization's owners and admins can make, rotate or revoke keys.")).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Create key' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Revoke' })).not.toBeInTheDocument();
    expect(localToday(new Date(2026, 0, 5))).toBe('2026-01-05');
  });
});
