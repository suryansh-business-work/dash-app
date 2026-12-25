import { checkForm, mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { ApiClients } from './ApiClients.tsx';
import { catalogue, definition, ORG, page } from './fixtures.ts';
import { clientSchema } from './schemas.ts';

const CLIENTS = `GET ${ORG}/m/api-clients`;
const SCOPES = `GET ${ORG}/api/catalogue`;
const client = (values: Record<string, unknown> = {}, id = 'c1') => record({
  name: 'Billing sync', owner: 'Asha Rao', contactEmail: 'billing@example.com', environment: 'production', scopes: ['read', 'delete'], status: 'active', rateLimit: 120,
  lastSuccessAt: '2026-12-18T10:00:00Z', lastFailureAt: '2026-12-17T10:00:00Z', lastError: 'Too many calls', notes: 'Runs at night', ...values,
}, { id, version: 3 });
const show = (role: 'owner' | 'member' = 'owner') => renderPage(<ApiClients title="API clients" />, { definition, session: sessionAs('developers', role) });
const row = (name: string) => screen.findByRole('row', { name: new RegExp(name) });

describe('the client form rules', () => {
  it('name every wrong field', () => {
    const { errors } = checkForm(clientSchema('2026-12-12'), { name: '', owner: '', contactEmail: 'nope', environment: 'moon', scopes: [], rateLimit: '0', notes: '', expiresOn: '2001-01-01' });
    expect(Object.keys(errors)).toEqual(['name', 'contactEmail', 'environment', 'rateLimit', 'expiresOn']);
  });
});

describe('API clients', () => {
  it('shows what each client may do and how its last calls went, by status', async () => {
    const api = mockApi({ [CLIENTS]: page([client(), client({ name: 'Plain', contactEmail: '', rateLimit: null, lastSuccessAt: null, lastFailureAt: null, lastError: null }, 'c2')]) });
    show();
    const first = await row('Billing sync');
    for (const text of ['billing@example.com', '120 per minute', 'Too many calls', 'Active', 'Production']) expect(within(first).getByText(text)).toBeInTheDocument();
    const plain = await row('Plain');
    expect(within(plain).getByText('Asha Rao')).toBeInTheDocument();
    expect(within(plain).getByText('60 per minute')).toBeInTheDocument();
    expect(within(plain).getAllByText('Never')).toHaveLength(2);
    expect(api.to(CLIENTS)[0]?.query.get('f.status')).toBe('active');
    await userEvent.click(screen.getByRole('tab', { name: 'All' }));
    await waitFor(() => expect(api.to(CLIENTS).at(-1)?.query.get('f.status')).toBeNull());
  });

  it('lets members look but not change', async () => {
    mockApi({ [CLIENTS]: page([client()]) });
    show('member');
    await row('Billing sync');
    expect(screen.getByText("Only the organization's owners and admins can make or change API clients.")).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'New client' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Suspend' })).not.toBeInTheDocument();
  });

  it('checks the form, then makes the client and shows its key once', async () => {
    const api = mockApi({ [CLIENTS]: page([]), [SCOPES]: catalogue, [`POST ${ORG}/clients`]: { client: client(), key: record({ name: 'x' }), secret: 'dk_live_secret' } });
    show();
    expect(await screen.findByText('No API clients here yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New client' }));
    const dialog = screen.getByRole('dialog', { name: 'New API client' });
    const create = within(dialog).getByRole('button', { name: 'Create client and key' });
    await userEvent.click(create);
    expect(await within(dialog).findByText('Client name is required')).toBeInTheDocument();
    expect(api.to(`POST ${ORG}/clients`)).toHaveLength(0);
    await userEvent.type(within(dialog).getByRole('textbox', { name: /Name/ }), 'Shop app');
    await userEvent.click(within(dialog).getByRole('button', { name: 'More options' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Environment' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Production' }));
    await userEvent.click(await within(dialog).findByRole('checkbox', { name: 'Webhooks' }));
    await userEvent.click(create);
    const reveal = await screen.findByRole('dialog', { name: 'Client and key created' });
    expect(within(reveal).getByDisplayValue('dk_live_secret')).toBeInTheDocument();
    expect(api.to(`POST ${ORG}/clients`)[0]?.body).toEqual({ name: 'Shop app', owner: '', contactEmail: '', environment: 'production', scopes: ['read', 'webhooks'], rateLimit: 60, notes: '', expiresOn: null });
    await userEvent.click(within(reveal).getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByDisplayValue('dk_live_secret')).not.toBeInTheDocument());
    expect(api.to(CLIENTS).length).toBeGreaterThan(1);
  });

  it('changes a client with the version that was read, and drops scopes that open nothing', async () => {
    const api = mockApi({ [CLIENTS]: page([client(), client({ name: 'Plain', rateLimit: null }, 'c2')]), [SCOPES]: catalogue, [`PUT ${ORG}/clients/c1`]: { status: 409, body: { error: 'Someone changed it a moment ago.' } } });
    show();
    await userEvent.click(within(await row('Billing sync')).getByRole('button', { name: 'Edit' }));
    const dialog = screen.getByRole('dialog', { name: 'Edit “Billing sync”' });
    expect(within(dialog).queryByLabelText('Key expires')).not.toBeInTheDocument();
    const limit = within(dialog).getByRole('textbox', { name: /Requests per minute/ });
    await userEvent.clear(limit);
    await userEvent.type(limit, '90');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Someone changed it a moment ago.')).toBeInTheDocument();
    api.set(`PUT ${ORG}/clients/c1`, { client: client() });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The client is saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${ORG}/clients/c1`).at(-1)?.body).toMatchObject({ scopes: ['read'], rateLimit: 90, version: 3 });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(await row('Plain')).getByRole('button', { name: 'Edit' }));
    expect(screen.getByRole('textbox', { name: /Requests per minute/ })).toHaveValue('60');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('suspends and activates after asking, and says when it fails', async () => {
    const api = mockApi({ [CLIENTS]: page([client(), client({ name: 'Paused', status: 'suspended' }, 'c2'), client({ name: 'Gone', status: 'revoked' }, 'c3')]), [`POST ${ORG}/clients/c1/status`]: { client: client() } });
    show();
    expect(within(await row('Gone')).queryByRole('button')).not.toBeInTheDocument();
    await userEvent.click(within(await row('Billing sync')).getByRole('button', { name: 'Suspend' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(`POST ${ORG}/clients/c1/status`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(within(await row('Billing sync')).getByRole('button', { name: 'Suspend' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Suspend client' }));
    expect(await screen.findByText('The client is suspended.')).toBeInTheDocument();
    expect(api.to(`POST ${ORG}/clients/c1/status`)[0]?.body).toEqual({ status: 'suspended' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(`POST ${ORG}/clients/c2/status`, { status: 400, body: { error: 'This client was revoked for good. Make a new one.' } });
    await userEvent.click(within(await row('Paused')).getByRole('button', { name: 'Activate' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Activate client' }));
    expect(await screen.findByText('This client was revoked for good. Make a new one.', {}, { timeout: 10_000 })).toBeInTheDocument();
  }, 20_000);

  it('revokes for good after asking', async () => {
    const api = mockApi({ [CLIENTS]: page([client()]), [`POST ${ORG}/clients/c1/status`]: { client: client() } });
    show();
    await userEvent.click(within(await row('Billing sync')).getByRole('button', { name: 'Revoke' }));
    expect(await screen.findByText('All its keys stop working at once. This cannot be undone.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Revoke client' }));
    expect(await screen.findByText('The client and its keys are revoked.')).toBeInTheDocument();
    expect(api.to(`POST ${ORG}/clients/c1/status`)[0]?.body).toEqual({ status: 'revoked' });
  });
});
