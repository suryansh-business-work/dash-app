import { mockApi, record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { ApiKeys } from './ApiKeys.tsx';
import { catalogue, definition, ORG, page } from './fixtures.ts';

const KEYS = `GET ${ORG}/m/api-keys`;
const CATALOGUE = `GET ${ORG}/api/catalogue`;
const SAVE = `PUT ${ORG}/keys/k1/records`;
const key = record({ name: 'Shop app', keyPrefix: 'dk_live_3f', scopes: ['read'], status: 'active', readPortals: ['hr', 'gone'], writePortals: ['crm'], recordsBy: 'asha@acme.com' }, { id: 'k1', version: 4 });
const show = (role: 'owner' | 'member' = 'owner') => renderPage(<ApiKeys title="API keys" />, { definition, session: sessionAs('developers', role) });
const choose = async (box: HTMLElement, option: string) => {
  await userEvent.click(box);
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

describe('the records a key may use', () => {
  it('stand in the list of keys, also for members', async () => {
    mockApi({ [KEYS]: page([key, record({ name: 'Plain', keyPrefix: 'dk_live_9z', scopes: [], status: 'active' }, { id: 'k2' })]) });
    show('member');
    expect(await screen.findByText('hr, gone, crm (read and change)')).toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /Plain/ })).getByText('None')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Records' })).not.toBeInTheDocument();
  });

  it('are changed on a key in use, with the version that was read', async () => {
    const api = mockApi({ [KEYS]: page([key]), [CATALOGUE]: catalogue, [SAVE]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { records: 'There is no portal "gone" to give access to.' } } } });
    show();
    await userEvent.click(within(await screen.findByRole('row', { name: /Shop app/ })).getByRole('button', { name: 'Records' }));
    const dialog = screen.getByRole('dialog', { name: 'Records for “Shop app”' });
    expect(await within(dialog).findByRole('combobox', { name: 'CRM' })).toHaveTextContent('Read and change');
    expect(within(dialog).getByRole('combobox', { name: 'Add a portal' })).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('There is no portal "gone" to give access to.')).toBeInTheDocument();
    api.set(SAVE, { key });
    await choose(within(dialog).getByRole('combobox', { name: 'gone' }), 'Take access away');
    await choose(within(dialog).getByRole('combobox', { name: 'CRM' }), 'Read');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The key is saved.')).toBeInTheDocument();
    expect(api.to(SAVE).at(-1)?.body).toEqual({ records: { crm: 'read', hr: 'read' }, version: 4 });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(KEYS).length).toBeGreaterThan(1);
  });

  it('change nothing on Cancel', async () => {
    const api = mockApi({ [KEYS]: page([key]), [CATALOGUE]: catalogue });
    show();
    await userEvent.click(within(await screen.findByRole('row', { name: /Shop app/ })).getByRole('button', { name: 'Records' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(SAVE)).toHaveLength(0);
  });

  it('are chosen when a key is made: none, until somebody adds a portal', async () => {
    const api = mockApi({ [KEYS]: page([]), [CATALOGUE]: catalogue, [`GET ${ORG}/m/api-clients`]: page([]), [`POST ${ORG}/keys`]: { key, secret: 'dk_live_secret' } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Create key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/Name/), 'Shop app');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Limits and access' }));
    await choose(await within(dialog).findByRole('combobox', { name: 'Add a portal' }), 'CRM');
    await choose(within(dialog).getByRole('combobox', { name: 'CRM' }), 'Read and change');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    expect(await screen.findByRole('dialog', { name: 'Key created' })).toBeInTheDocument();
    expect(api.to(`POST ${ORG}/keys`)[0]?.body).toMatchObject({ name: 'Shop app', records: { crm: 'write' } });
  });
});
