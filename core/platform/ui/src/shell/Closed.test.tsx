import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { request } from '../api.ts';
import { dateTimeText } from '../i18n/formats.ts';
import { PortalApp } from '../PortalApp.tsx';
import { definition, jsonResponse, session } from '../test/fixtures.ts';
import type { Closed, Session } from '../types.ts';

const refused = (closed: Closed) => jsonResponse({ error: closed.message, closed }, 503);
const updates: Closed = { mode: 'maintenance', message: 'We move to a bigger server.', endsAt: '2099-12-20T06:30:00Z' };

/** The session as `answer` says at the moment, everything else empty. */
function server(answer: () => Response | Promise<Response>) {
  vi.stubGlobal('fetch', vi.fn(async (url: string) => (url.startsWith('/api/session') ? answer() : jsonResponse({ items: [], kpis: [], charts: [] }))));
}

const custom = { overview: () => <textarea aria-label="Note" /> };
const open = () => render(<PortalApp definition={definition} custom={custom} />);

describe('a closed portal', () => {
  beforeEach(() => window.history.pushState({}, '', '/o/acme'));
  afterEach(() => vi.useRealTimers());

  it('says so on the whole screen and opens when a try finds it open', async () => {
    let answer = refused(updates);
    server(() => answer.clone());
    open();
    expect(await screen.findByRole('dialog', { name: 'CRM is closed for maintenance' })).toHaveAccessibleDescription('We move to a bigger server.');
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('CRM is closed for maintenance');
    expect(screen.getByText(`We expect to open again on ${dateTimeText(new Date(updates.endsAt!))}.`)).toBeInTheDocument();

    answer = refused({ mode: 'coming-soon', message: ' ', endsAt: null });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('dialog', { name: 'CRM is not open yet' })).toHaveAccessibleDescription('Please come back later. Nothing you saved is lost.');
    expect(screen.queryByText(/We expect to open/)).not.toBeInTheDocument();

    answer = jsonResponse(session);
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByLabelText('Note')).toBeInTheDocument();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('closes over an open page, keeps what was typed and opens by itself', async () => {
    server(() => jsonResponse(session));
    open();
    await userEvent.type(await screen.findByLabelText('Note'), 'Half a sentence');
    vi.useFakeTimers();
    vi.stubGlobal('fetch', vi.fn(async () => refused(updates)));
    await act(async () => {
      await expect(request('/api/o/acme/summary')).rejects.toMatchObject({ status: 503 });
    });
    expect(screen.getByRole('dialog', { name: 'CRM is closed for maintenance' })).toBeInTheDocument();

    server(() => jsonResponse(session));
    await act(() => vi.advanceTimersByTimeAsync(61_000));
    expect(screen.queryByRole('heading', { name: 'CRM is closed for maintenance' })).not.toBeInTheDocument();
    expect(screen.getByLabelText('Note')).toHaveValue('Half a sentence');
  });

  it('lets platform admins in and tells them on every page', async () => {
    const admin = (closed: Closed | null): Session => ({ ...session, user: { ...session.user, admin: true }, portal: { ...session.portal, closed } });
    const banner = /^CRM is closed for maintenance\. Only platform admins can open it\./;
    server(() => jsonResponse(admin(updates)));
    const { unmount } = open();
    expect(await screen.findByText(banner)).toHaveTextContent(`It opens by itself on ${dateTimeText(new Date(updates.endsAt!))}.`);
    expect(screen.getByLabelText('Note')).toBeInTheDocument();
    unmount();

    window.history.pushState({}, '', '/o/nobody');
    server(() => jsonResponse(admin({ ...updates, endsAt: null })));
    const bare = open();
    expect(await screen.findByText(banner)).not.toHaveTextContent('by itself');
    bare.unmount();

    window.history.pushState({}, '', '/o/acme');
    server(() => jsonResponse(admin({ ...updates, endsAt: '2020-01-01T00:00:00Z' })));
    open();
    expect(await screen.findByLabelText('Note')).toBeInTheDocument();
    expect(screen.queryByText(banner)).not.toBeInTheDocument();
  });
});
