/** The keys of the organization's apps, and the archive by type. */
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ApiKey, TypeCount } from './api.ts';
import { ApiKeys } from './ApiKeys.tsx';
import { definition, LEGAL, member, owner } from './fixtures.ts';
import { Types } from './Types.tsx';

const KEYS = `${LEGAL}/api-keys`;
const key = (more: Partial<ApiKey> = {}): ApiKey => ({ id: 'k1', name: 'Shop app', opens: ['policies', 'blocks'], ending: 'x9f2', createdBy: 'boss@acme.com', createdAt: '2026-12-01T09:00:00Z', usedAt: null, ...more });
const dialog = () => within(screen.getByRole('dialog'));

describe('Keys for the apps of the organization', () => {
  it('makes a key, shows it once and copies it', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: { keys: [] }, [`POST ${KEYS}`]: { status: 422, body: { error: 'Check the fields', fields: { name: 'You have 20 keys' } } } });
    renderPage(<ApiKeys />, { definition, session: owner });
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue();
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByText('No keys yet.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'New key' }));
    await user.click(dialog().getByRole('button', { name: 'Make the key' }));
    expect(await screen.findByText('Give the key a name')).toBeInTheDocument();
    expect(screen.getByText('Pick what it opens')).toBeInTheDocument();
    await user.type(dialog().getByLabelText('Name'), 'Shop app');
    await user.click(dialog().getByLabelText('Policies to accept'));
    await user.click(dialog().getByLabelText('Blocked accounts'));
    await user.click(dialog().getByLabelText('Policies to accept'));
    await user.click(dialog().getByRole('button', { name: 'Make the key' }));
    expect(await screen.findByText('You have 20 keys')).toBeInTheDocument();
    api.set(`POST ${KEYS}`, { ...key(), key: 'lgk_secret' });
    api.set(`GET ${KEYS}`, { keys: [key()] });
    await user.click(dialog().getByRole('button', { name: 'Make the key' }));
    expect(await screen.findByText('lgk_secret')).toBeInTheDocument();
    expect(api.to(`POST ${KEYS}`)[1]?.body).toEqual({ name: 'Shop app', opens: ['blocks'] });
    expect(await screen.findByText(/Policies to accept, Blocked accounts · made by boss@acme.com · never used/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Copy' }));
    expect(await screen.findByText('Key copied.')).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledWith('lgk_secret');
    writeText.mockRejectedValue(new Error('no'));
    await user.click(screen.getByRole('button', { name: 'Copy' }));
    expect(await screen.findByText('Could not copy it. Select the key and copy it.', undefined, { timeout: 10_000 })).toBeInTheDocument();
    await user.click(within(screen.getByText('lgk_secret').closest<HTMLElement>('[role=alert]')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('lgk_secret')).not.toBeInTheDocument();
  }, 30_000);

  it('revokes a key only after a yes', async () => {
    const api = mockApi({ [`GET ${KEYS}`]: { keys: [key({ usedAt: '2026-12-10T09:00:00Z' })] }, [`DELETE ${KEYS}/k1`]: { id: 'k1' } });
    renderPage(<ApiKeys />, { definition, session: owner });
    expect(await screen.findByText(/last used /)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New key' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke Shop app' }));
    await userEvent.click(dialog().getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke Shop app' }));
    api.set(`GET ${KEYS}`, { keys: [] });
    await userEvent.click(dialog().getByRole('button', { name: 'Revoke' }));
    expect(await screen.findByText('No keys yet.')).toBeInTheDocument();
    expect(api.to(`DELETE ${KEYS}/k1`)).toHaveLength(1);
  });

  it('says when they could not be loaded', async () => {
    mockApi({ [`GET ${KEYS}`]: { status: 500, body: { error: 'Keys are down' } } });
    renderPage(<ApiKeys />, { definition, session: owner });
    expect(await screen.findByText('Keys are down')).toBeInTheDocument();
  });
});

describe('The archive by type', () => {
  const AT = `${LEGAL}/types`;
  const types: TypeCount[] = [
    { module: 'documents', type: 'Lease', count: 120, done: 3, items: [{ id: 'd1', title: 'Office lease', number: 'DOC-000001' }] },
    { module: 'policies', type: 'Privacy', count: 1, done: 1, items: [{ id: 'p1', title: 'Privacy Policy', number: null }] },
  ];

  it('finds a type and lists what is in it', async () => {
    mockApi({ [`GET ${AT}`]: { types } });
    renderPage(<Types title="By type" />, { definition, session: member });
    expect(screen.getByLabelText('Loading')).toBeInTheDocument();
    expect(await screen.findByText('Lease')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search types'), 'zzz');
    expect(screen.getByText('No type has that name.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Search types'));
    await userEvent.click(screen.getByText('Lease'));
    expect(dialog().getByText('120 in Documents, 3 signed')).toBeInTheDocument();
    expect(dialog().getByRole('link', { name: 'Office lease' })).toHaveAttribute('href', '/o/acme/documents?open=d1');
    expect(dialog().getByText(/DOC-000001/)).toBeInTheDocument();
    expect(dialog().getByText('The first 1 are shown.')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByText('Privacy'));
    expect(dialog().getByText('1 in Policies, 1 published')).toBeInTheDocument();
    expect(dialog().queryByText(/are shown/)).not.toBeInTheDocument();
    await userEvent.click(dialog().getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when there is nothing, and when it could not load', async () => {
    const api = mockApi({ [`GET ${AT}`]: { types: [] } });
    const first = renderPage(<Types title="By type" />, { definition, session: member });
    expect(await screen.findByText('No documents or policies yet.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${AT}`, { status: 500, body: { error: 'Counting failed' } });
    renderPage(<Types title="By type" />, { definition, session: member });
    expect(await screen.findByText('Counting failed')).toBeInTheDocument();
  });
});
