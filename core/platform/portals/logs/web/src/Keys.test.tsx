import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { LogKey } from './api.ts';
import { API, asMember, asOwner } from './fixtures.ts';
import { Keys } from './Keys.tsx';

const PATH = `${API}/log-keys`;
const key = (more: Partial<LogKey>): LogKey => ({
  id: 'k1', name: 'Web shop', may: 'write', ends: 'ab12', by: 'olga@acme.com', createdAt: '2026-12-01T10:00:00Z', usedAt: '2026-12-12T09:00:00Z', revokedAt: null, logs: 1200, sites: ['https://shop.example'], ...more,
});
const copied = (writeText: () => Promise<void>) => Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });

describe('Keys', () => {
  it('makes a key and shows it once', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { items: [] }, [`POST ${PATH}`]: { ...key({}), key: 'dlk_secret' } });
    renderPage(<Keys title="API keys" />, asOwner);
    expect(await screen.findByText('No key yet. Make one and your apps can send their logs.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New key' }));
    await userEvent.click(screen.getByRole('button', { name: 'Make the key' }));
    expect(await screen.findByText('Say what uses it.')).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)).toHaveLength(0);
    await userEvent.type(screen.getByLabelText('What uses it'), ' Reports ');
    await userEvent.click(screen.getByRole('radio', { name: 'Read logs' }));
    api.set(`GET ${PATH}`, { items: [key({ name: 'Reports', may: 'read' })] });
    await userEvent.click(screen.getByRole('button', { name: 'Make the key' }));
    expect(await screen.findByText('dlk_secret')).toBeInTheDocument();
    expect(api.to(`POST ${PATH}`)[0]?.body).toEqual({ name: 'Reports', may: 'read', sites: [] });
    expect(await screen.findByRole('row', { name: 'Reports' })).toHaveTextContent('Works');

    const write = vi.fn(() => Promise.resolve());
    copied(write);
    await userEvent.click(screen.getByRole('button', { name: 'Copy' }));
    expect(await screen.findByText('Copied.')).toBeInTheDocument();
    expect(write).toHaveBeenCalledWith('dlk_secret');
    await userEvent.click(within(screen.getByText(/only time the key is shown/).closest('[role=alert]')!).getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('dlk_secret')).not.toBeInTheDocument();
  }, 20_000);

  it('closes the form without a key, and says when the copy is refused', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { items: [] }, [`POST ${PATH}`]: { ...key({}), key: 'dlk_secret' } });
    renderPage(<Keys title="API keys" />, asOwner);
    await userEvent.click(await screen.findByRole('button', { name: 'New key' }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New key' }));
    await userEvent.type(screen.getByLabelText('What uses it'), 'Shop');
    await userEvent.type(screen.getByLabelText('Websites it works on (optional)'), 'https://shop.example{enter}https://www.shop.example');
    await userEvent.click(screen.getByRole('button', { name: 'Make the key' }));
    await screen.findByText('dlk_secret');
    expect(api.to(`POST ${PATH}`)[0]?.body).toMatchObject({ sites: ['https://shop.example', 'https://www.shop.example'] });
    copied(() => Promise.reject(new Error('The browser refused.')));
    await userEvent.click(screen.getByRole('button', { name: 'Copy' }));
    expect(await screen.findByText('The browser refused.')).toBeInTheDocument();
  }, 20_000);

  it('revokes a key after asking', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { items: [key({})] }, [`DELETE ${PATH}/k1`]: { status: 409, body: { error: 'It is revoked already.' } } });
    renderPage(<Keys title="API keys" />, asOwner);
    await userEvent.click(await screen.findByRole('row', { name: 'Web shop' }));
    const panel = await screen.findByRole('dialog');
    expect(panel).toHaveTextContent('ab12');
    expect(panel).toHaveTextContent('1,200');
    expect(panel).toHaveTextContent('https://shop.example');
    const revoke = async (answer: string) => {
      await userEvent.click(await within(panel).findByRole('button', { name: 'Revoke this key' }));
      const ask = (await screen.findByText('Revoke Web shop?')).closest('[role=dialog]') as HTMLElement;
      await userEvent.click(within(ask).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByText('Revoke Web shop?')).not.toBeInTheDocument());
    };
    await revoke('Cancel');
    expect(api.to(`DELETE ${PATH}/k1`)).toHaveLength(0);
    await revoke('Revoke');
    expect(await screen.findByText('It is revoked already.')).toBeInTheDocument();
    api.set(`DELETE ${PATH}/k1`, { revoked: true });
    api.set(`GET ${PATH}`, { items: [key({ revokedAt: '2026-12-12T09:00:00Z' })] });
    await revoke('Revoke');
    expect(await screen.findByText('Revoked')).toBeInTheDocument();
  }, 20_000);

  it('shows a revoked key that was never used', async () => {
    mockApi({ [`GET ${PATH}`]: { items: [key({ may: 'read', usedAt: null, revokedAt: '2026-12-12T09:00:00Z' }), key({ id: 'k2', name: 'Server', sites: [] })] } });
    renderPage(<Keys title="API keys" />, asOwner);
    await userEvent.click(await screen.findByRole('row', { name: 'Web shop' }));
    const panel = await screen.findByRole('dialog');
    expect(panel).toHaveTextContent('Never');
    expect(within(panel).queryByRole('button', { name: 'Revoke this key' })).not.toBeInTheDocument();
    await userEvent.click(within(panel).getByRole('button', { name: /close/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('row', { name: 'Server' }));
    expect(await screen.findByRole('dialog')).toHaveTextContent('Every website and server');
  });

  it('keeps keys from members, and says when they cannot be read', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { status: 500, body: { error: 'Not now' } } });
    const view = renderPage(<Keys title="API keys" />, asMember);
    expect(screen.getByText(/Only the organization's owners and admins/)).toBeInTheDocument();
    expect(screen.getByLabelText('Send a log')).toHaveTextContent('/api/logs/v1/ingest');
    expect(api.calls).toHaveLength(0);
    view.unmount();
    renderPage(<Keys title="API keys" />, asOwner);
    expect(await screen.findByText('Not now')).toBeInTheDocument();
  });
});
