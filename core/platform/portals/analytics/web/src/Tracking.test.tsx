import { mockApi as fake, record } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { IngestKey } from './api.ts';
import { API, M, emptyPage, member, show } from './fixtures.ts';
import { sample, tag, Tracking } from './Tracking.tsx';

const settings = { collecting: true, samplePercent: 100, excludedEvents: [], excludedPaths: [], goalEvents: ['sign_up'], utcOffsetMinutes: null, retentionDays: null };
const mockApi = (routes: Parameters<typeof fake>[0]) => fake({ [`GET ${API}/settings`]: settings, ...routes });
const web = record({ name: 'Web app', kind: 'web-app', status: 'active' }, { id: 'src1' });
const key: IngestKey = { id: 'k1', sourceId: 'src1', prefix: 'pak_1234abcd', createdBy: 'asha@acme.com', createdAt: '2026-12-01T10:00:00Z', lastUsedAt: null, revokedAt: null };

describe('Tracking', () => {
  it('keeps keys from members', async () => {
    const api = mockApi({ [`GET ${M}/sources`]: emptyPage });
    show(<Tracking title="Tracking setup" />, member);
    expect(await screen.findByText('Only owners and admins can see and create ingestion keys.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/keys`)).toHaveLength(0);
  });

  it('asks for a source, then shows the new key once', async () => {
    const api = mockApi({
      [`GET ${M}/sources`]: { ...emptyPage, items: [web], total: 1 },
      [`GET ${API}/keys`]: { keys: [] },
      [`POST ${API}/keys`]: { ...key, key: 'pak_secret' },
    });
    show(<Tracking title="Tracking setup" />);
    expect(await screen.findByText('No keys yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    expect(within(dialog).getByText('Choose a source')).toBeInTheDocument();
    expect(api.to(`POST ${API}/keys`)).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Source' }));
    await userEvent.click(screen.getByRole('option', { name: 'Web app' }));
    api.set(`GET ${API}/keys`, { keys: [key] });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    expect(await screen.findByLabelText('New key')).toHaveTextContent('pak_secret');
    expect(api.to(`POST ${API}/keys`)[0]?.body).toEqual({ sourceId: 'src1' });
    expect(await screen.findByText('pak_1234abcd…')).toBeInTheDocument();
  });

  it('revokes a key after asking', async () => {
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    const api = mockApi({
      [`GET ${M}/sources`]: { ...emptyPage, items: [web], total: 1 },
      [`GET ${API}/keys`]: { keys: [key] },
      [`POST ${API}/keys/k1/revoke`]: { revoked: true },
    });
    show(<Tracking title="Tracking setup" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
    expect(api.to(`POST ${API}/keys/k1/revoke`)).toHaveLength(1);
    expect(screen.getByText('Web app', { selector: 'td' })).toBeInTheDocument();
  });

  it('writes an example request with the key', () => {
    expect(sample('https://analytics.example.test', 'pak_x')).toContain("x-analytics-key: pak_x");
    expect(tag('https://analytics.example.test', 'pak_x')).toBe('<script defer src="https://analytics.example.test/tracker.js" data-key="pak_x"></script>');
  });

  it('asks for a source before any key can be made', async () => {
    mockApi({ [`GET ${M}/sources`]: emptyPage, [`GET ${API}/keys`]: { keys: [] } });
    show(<Tracking title="Tracking setup" />);
    expect(await screen.findByText(/Add a source below first/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New key' })).toBeDisabled();
  });

  it('names sources it cannot find, shows revoked keys, and keeps a key when the question is declined', async () => {
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const api = mockApi({
      [`GET ${M}/sources`]: { ...emptyPage, items: [record({}, { id: 'src2' })], total: 1 },
      [`GET ${API}/keys`]: { keys: [{ ...key, id: 'k2', sourceId: 'gone' }, { ...key, id: 'k3', prefix: 'pak_old', revokedAt: '2026-12-02T10:00:00Z' }] },
    });
    show(<Tracking title="Tracking setup" />);
    expect(await screen.findAllByText('Deleted source')).toHaveLength(2);
    expect(screen.getByText('Revoked')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Revoke' })).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Revoke' }));
    expect(confirm).toHaveBeenCalledWith('Revoke pak_1234abcd…? Apps using it stop sending at once.');
    expect(api.calls.filter((c) => c.method === 'POST')).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'New key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Source' }));
    expect(screen.getByRole('option', { name: 'src2' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('option', { name: 'src2' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when a key could not be revoked', async () => {
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    mockApi({
      [`GET ${M}/sources`]: { ...emptyPage, items: [web], total: 1 },
      [`GET ${API}/keys`]: { keys: [key] },
      [`POST ${API}/keys/k1/revoke`]: { status: 409, body: { error: 'That key is already revoked' } },
    });
    show(<Tracking title="Tracking setup" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
    expect(await screen.findByText('That key is already revoked')).toBeInTheDocument();
  });

  it('hides the new key once it is dismissed', async () => {
    mockApi({
      [`GET ${M}/sources`]: { ...emptyPage, items: [web], total: 1 },
      [`GET ${API}/keys`]: { keys: [] },
      [`POST ${API}/keys`]: { ...key, key: 'pak_secret' },
    });
    show(<Tracking title="Tracking setup" />);
    await userEvent.click(await screen.findByRole('button', { name: 'New key' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Source' }));
    await userEvent.click(screen.getByRole('option', { name: 'Web app' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create key' }));
    expect(await screen.findByLabelText('Example request')).toHaveTextContent('pak_secret');
    expect(screen.getByLabelText('Website tag')).toHaveTextContent('data-key="pak_secret"');
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByLabelText('New key')).not.toBeInTheDocument();
  });
});
