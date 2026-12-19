import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { StrictMode } from 'react';
import { Route, Routes, useLocation } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { PortalApp } from '../PortalApp.tsx';
import { definition, session } from '../test/fixtures.ts';
import { mockApi, renderPage, sessionAs } from '../testing.tsx';
import type { ChartSpec } from '../types.ts';
import type { BoardAnswer, BoardLink, SharedAnswer } from './api.ts';
import { BoardPage, TvPage } from './BoardPage.tsx';
import { BoardScreen } from './BoardScreen.tsx';
import { ShareBoard } from './ShareBoard.tsx';

// Chart.js cannot draw in jsdom, and fails when a chart changes there.
vi.mock('react-chartjs-2', () => {
  const stub = (props: { 'aria-label'?: string }) => <canvas role="img" aria-label={props['aria-label']} />;
  return { Line: stub, Bar: stub, Doughnut: stub };
});

const chart = (id: string): ChartSpec => ({ id, title: `Chart ${id}`, description: 'Count', type: 'bar', axis: 'category', labels: ['New'], series: [{ key: 'n', label: 'N', data: [3] }], format: 'number' });
const board = (extra: Partial<BoardAnswer> = {}): BoardAnswer => ({
  id: 'live', name: 'Live board', every: 60, at: '2026-12-19T10:00:00Z',
  kpis: [{ id: 'now', label: 'Here now', value: 7, format: 'number', hint: 'In any portal' }], charts: [chart('a')], ...extra,
});
const link = (extra: Partial<BoardLink> = {}): BoardLink => ({
  id: 'l1', label: 'Lobby TV', locked: false, status: 'active', uses: 0, createdBy: 'asha@acme.com', createdAt: '2026-12-18T10:00:00Z', expiresAt: '2027-01-18T10:00:00Z', lastUsedAt: null, ...extra,
});
const BOARD = 'GET /api/o/acme/boards/live';
const LINKS = '/api/o/acme/boards/live/links';

/** A property jsdom does not have, for one test. */
const undo: Array<() => void> = [];
function give(target: object, name: string, value: PropertyDescriptor) {
  Object.defineProperty(target, name, { configurable: true, ...value });
  undo.push(() => { delete (target as Record<string, unknown>)[name]; });
}
afterEach(() => {
  vi.useRealTimers();
  undo.splice(0).forEach((back) => back());
  window.history.pushState({}, '', '/');
});

function Where() {
  return <output>{useLocation().pathname}</output>;
}

describe('A dashboard of an extension', () => {
  const page = (who = session) => renderPage(<BoardPage id="live" title="Live board" description="Who is here." />, { session: who });

  it('shows its figures, reads them again, and says when it could not', async () => {
    const api = mockApi({ [BOARD]: board({ every: 1 }) });
    page();
    expect(await screen.findByText('Here now')).toBeInTheDocument();
    expect(screen.getByText(/^Updated /)).toBeInTheDocument();
    expect(api.to(BOARD)[0]!.query.get('today')).toMatch(/^\d{4}-\d\d-\d\d$/);
    api.set(BOARD, { status: 503, body: { error: 'Busy' } });
    expect(await screen.findByText(/^No connection\. Figures of /)).toBeInTheDocument();
    expect(screen.getByText('Here now')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'TV view' })).toHaveAttribute('href', '/tv/acme/live');
  });

  it('says what went wrong, and offers links only to who may share', async () => {
    mockApi({ [BOARD]: { status: 403, body: { error: 'Only admins can open this dashboard.' } } });
    page(sessionAs('crm', 'member'));
    expect(await screen.findByText('Only admins can open this dashboard.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Share' })).not.toBeInTheDocument();
  });

  it('opens on a TV, and goes back to its page', async () => {
    const api = mockApi({ [BOARD]: { status: 500, body: { error: 'Out of order' } } });
    renderPage(<><Where /><Routes><Route path="/tv/acme/live" element={<TvPage id="live" />} /><Route path="*" element={null} /></Routes></>, { path: '/tv/acme/live' });
    expect(await screen.findByText('Out of order')).toBeInTheDocument();
    api.set(BOARD, board());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { name: 'Live board' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close the TV view' }));
    expect(screen.getByRole('status')).toHaveTextContent('/o/acme/live');
  });
});

describe('The TV screen', () => {
  const org = session.orgs[0]!;
  const five = ['a', 'b', 'c', 'd', 'e'].map(chart);
  const show = (answer: BoardAnswer, onLeave = () => {}) => renderPage(<BoardScreen org={org} board={answer} stale={false} onLeave={onLeave} />);
  const charts = () => screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent);
  const wait = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });

  it('lets more than four charts take turns, until someone stays on them', () => {
    vi.useFakeTimers();
    show(board({ charts: five }));
    expect(charts()).toEqual(['Chart a', 'Chart b', 'Chart c', 'Chart d']);
    expect(screen.getByText('1 of 2')).toBeInTheDocument();
    wait(20_000);
    expect(charts()).toEqual(['Chart e']);
    fireEvent.click(screen.getByRole('button', { name: 'Stay on these charts' }));
    wait(60_000);
    expect(charts()).toEqual(['Chart e']);
    fireEvent.click(screen.getByRole('button', { name: 'Next charts' }));
    expect(charts()[0]).toBe('Chart a');
    fireEvent.click(screen.getByRole('button', { name: 'Change charts by itself' }));
    wait(20_000);
    expect(charts()).toEqual(['Chart e']);
  });

  it('scrolls like a page on a phone, and works without numbers', () => {
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: false, media: query, addEventListener: () => {}, removeEventListener: () => {} }));
    show(board()).unmount();
    show(board({ charts: five, kpis: [] }));
    expect(charts()).toHaveLength(5);
    expect(screen.queryByRole('button', { name: 'Next charts' })).not.toBeInTheDocument();
    expect(screen.queryByText('Here now')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Full screen' })).not.toBeInTheDocument();
  });

  it('switches the full screen on and off', async () => {
    let full: Element | null = null;
    const enter = vi.fn(async () => { full = document.documentElement; });
    give(document, 'fullscreenEnabled', { value: true });
    give(document, 'fullscreenElement', { get: () => full });
    give(document, 'exitFullscreen', { value: vi.fn(async () => { throw new TypeError('Refused'); }) });
    give(document.documentElement, 'requestFullscreen', { value: enter });
    show(board());
    await userEvent.click(screen.getByRole('button', { name: 'Full screen' }));
    expect(enter).toHaveBeenCalled();
    fireEvent(document, new Event('fullscreenchange'));
    await userEvent.click(await screen.findByRole('button', { name: 'Leave full screen' }));
    expect(document.exitFullscreen).toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Leave full screen' })).toBeInTheDocument();
  });

  it('keeps the screen awake while it is open', async () => {
    const release = vi.fn(async () => {});
    const ask = vi.fn(async () => ({ release }));
    give(navigator, 'wakeLock', { value: { request: ask } });
    const { unmount } = show(board());
    await waitFor(() => expect(ask).toHaveBeenCalledTimes(1));
    give(document, 'visibilityState', { value: 'hidden' });
    fireEvent(document, new Event('visibilitychange'));
    expect(ask).toHaveBeenCalledTimes(1);
    unmount();
    expect(release).toHaveBeenCalledTimes(1);
  });

  it('lets go of a lock that came too late, and lives without one', async () => {
    const release = vi.fn(async () => {});
    let grant: (lock: unknown) => void = () => {};
    const request = vi.fn(() => new Promise((done) => { grant = done; }));
    give(navigator, 'wakeLock', { value: { request } });
    show(board()).unmount();
    grant({ release });
    await waitFor(() => expect(release).toHaveBeenCalledTimes(1));
    request.mockRejectedValueOnce(new Error('Battery is low'));
    show(board());
    expect(screen.getByText('Here now')).toBeInTheDocument();
  });
});

describe('Sharing a dashboard', () => {
  const open = (onClose = () => {}) => renderPage(<ShareBoard id="live" name="Live board" onClose={onClose} />);

  it('makes a link, shows its address once, and copies it', async () => {
    const copied = vi.fn(async (_: string) => {});
    const user = userEvent.setup();
    give(navigator, 'clipboard', { value: { writeText: copied } });
    const url = 'https://crm.dashapp.cloud/shared/abc';
    const api = mockApi({ [`GET ${LINKS}`]: { items: [] }, [`POST ${LINKS}`]: { status: 201, body: link({ url }) } });
    open();
    expect(await screen.findByText('None yet.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Make a link' }));
    expect(await screen.findByText('Say what the link is for.')).toBeInTheDocument();
    await user.type(screen.getByRole('textbox', { name: /What is it for/ }), 'Lobby TV');
    await user.type(screen.getByLabelText('Password'), 'short');
    await user.click(screen.getByRole('button', { name: 'Make a link' }));
    expect(await screen.findByText('Use at least 8 characters, or leave it empty.')).toBeInTheDocument();
    await user.type(screen.getByLabelText('Password'), 'er word');
    api.set(`GET ${LINKS}`, { items: [link({ locked: true })] });
    await user.click(screen.getByRole('button', { name: 'Make a link' }));
    expect(await screen.findByDisplayValue(url)).toBeInTheDocument();
    expect(api.to(`POST ${LINKS}`)[0]!.body).toEqual({ label: 'Lobby TV', days: 30, password: 'shorter word' });
    expect(await screen.findByText(/not opened yet · with a password · asha@acme.com/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(copied).toHaveBeenCalledWith(url);
    expect(await screen.findByText('Link copied')).toBeInTheDocument();
    copied.mockRejectedValueOnce(new Error('Refused'));
    await user.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(await screen.findByText(/did not let the link be copied/)).toBeInTheDocument();

    // Once it is revoked, its address goes too.
    api.set(`POST ${LINKS}/l1/revoke`, link({ status: 'revoked' }));
    await user.click(screen.getByRole('button', { name: 'Revoke the link “Lobby TV”' }));
    await user.click(within(await screen.findByRole('alertdialog').catch(() => screen.getAllByRole('dialog').at(-1)!)).getByRole('button', { name: 'Revoke' }));
    await waitFor(() => expect(screen.queryByDisplayValue(url)).not.toBeInTheDocument());
  });

  it('needs no password, and takes a link back only after a yes', async () => {
    const url = 'https://crm.dashapp.cloud/shared/new';
    const old = [
      link({ uses: 1, lastUsedAt: '2026-12-18T10:00:00Z' }), link({ id: 'l2', label: 'Board meeting', status: 'expired', uses: 4, lastUsedAt: '2026-12-17T10:00:00Z', expiresAt: null }),
      link({ id: 'l3', label: 'Old TV', status: 'revoked' }),
    ];
    const onClose = vi.fn();
    const api = mockApi({ [`GET ${LINKS}`]: { items: old }, [`POST ${LINKS}`]: { status: 201, body: link({ id: 'l9', url }) } });
    open(onClose);
    expect(await screen.findByText(/opened once/)).toBeInTheDocument();
    expect(screen.getByText(/^opened 4 times, last /)).toBeInTheDocument();
    expect(screen.getByText('Expired')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: /^Revoke the link/ })).toHaveLength(1);
    await userEvent.type(screen.getByRole('textbox', { name: /What is it for/ }), 'Office TV');
    await userEvent.click(screen.getByRole('button', { name: 'Make a link' }));
    expect(await screen.findByDisplayValue(url)).toBeInTheDocument();
    expect(api.to(`POST ${LINKS}`)[0]!.body).toMatchObject({ password: null });

    const revoke = async (answer: string) => {
      await userEvent.click(screen.getByRole('button', { name: 'Revoke the link “Lobby TV”' }));
      await userEvent.click(await screen.findByRole('button', { name: answer }));
    };
    await revoke('Cancel');
    expect(api.to(`POST ${LINKS}/l1/revoke`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument());
    api.set(`POST ${LINKS}/l1/revoke`, { status: 404, body: { error: 'This link is gone.' } });
    await revoke('Revoke');
    expect(await screen.findByText('This link is gone.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument());
    api.set(`POST ${LINKS}/l1/revoke`, link({ status: 'revoked' }));
    await revoke('Revoke');
    expect(await screen.findByText('The link is revoked.')).toBeInTheDocument();
    // The address of the other link stays until the dialog closes.
    expect(screen.getByDisplayValue(url)).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
  });

  it('says when the links cannot be read', async () => {
    mockApi({ [`GET ${LINKS}`]: { status: 500, body: { error: 'Out of order' } } });
    open();
    expect(await screen.findByText('Out of order')).toBeInTheDocument();
  });
});

describe('In a portal', () => {
  const SUMMARY = { kpis: board().kpis, charts: [chart('a')] };

  it('the overview goes on a TV and behind a link', async () => {
    mockApi({
      'GET /api/session': session, 'GET /api/o/acme/summary': SUMMARY, 'GET /api/o/acme/boards/overview': board({ id: 'overview', name: 'CRM' }),
      'GET /api/o/acme/boards/overview/links': { items: [] },
    });
    window.history.pushState({}, '', '/o/acme');
    render(<PortalApp definition={definition} />);
    await userEvent.click(await screen.findByRole('button', { name: 'Share' }));
    const dialog = await screen.findByRole('dialog', { name: 'Share “CRM”' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('link', { name: 'TV view' }));
    expect(await screen.findByRole('button', { name: 'Close the TV view' })).toBeInTheDocument();
    expect(screen.queryByRole('navigation')).not.toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Acme Corp · CRM · DashApp'));
    await userEvent.click(screen.getByRole('button', { name: 'Close the TV view' }));
    expect(await screen.findByRole('button', { name: 'Share' })).toBeInTheDocument();
  });

  it('an overview without figures has nothing to share', async () => {
    mockApi({ 'GET /api/session': session, 'GET /api/o/acme/summary': { kpis: [], charts: [] } });
    window.history.pushState({}, '', '/o/acme');
    render(<PortalApp definition={{ ...definition, kpis: [], widgets: [] }} />);
    expect(await screen.findByRole('button', { name: 'Refresh overview' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Share' })).not.toBeInTheDocument();
  });
});

describe('A shared dashboard', () => {
  const SHARED = 'POST /api/shared/abc';
  const shared = (extra: Partial<SharedAnswer> = {}): SharedAnswer => ({ ...board(), org: { name: 'Acme Corp', brand: null }, expiresAt: null, pass: null, ...extra });
  const open = (path = '/shared/abc') => {
    window.history.pushState({}, '', path);
    return render(<StrictMode><PortalApp definition={definition} /></StrictMode>);
  };

  it('opens without signing in, counts once, and stays fresh', async () => {
    const api = mockApi({ [SHARED]: shared({ every: 1 }) });
    const { unmount } = open();
    expect(await screen.findByRole('heading', { name: 'Live board' })).toBeInTheDocument();
    expect(screen.getByText('Acme Corp')).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe('Live board · Acme Corp'));
    expect(document.querySelector('meta[name="robots"]')).toHaveAttribute('content', 'noindex');
    await waitFor(() => expect(api.to(SHARED).length).toBeGreaterThan(1));
    expect(api.to(SHARED).filter((call) => !(call.body as { again?: boolean }).again)).toHaveLength(1);
    expect(api.to('GET /api/session')).toHaveLength(0);
    api.set(SHARED, () => { throw new TypeError('Failed to fetch'); });
    expect(await screen.findByText(/^No connection/)).toBeInTheDocument();
    api.set(SHARED, { status: 410, body: { error: 'This link was revoked.', status: 'revoked' } });
    expect(await screen.findByText('This link does not work any more')).toBeInTheDocument();
    expect(screen.queryByText('Here now')).not.toBeInTheDocument();
    unmount();
    expect(document.querySelector('meta[name="robots"]')).toBeNull();
  });

  it('asks for its password', async () => {
    const api = mockApi({ [SHARED]: { status: 423, body: { error: 'Enter the password of this link.', locked: true } } });
    open('/shared/abc/');
    await userEvent.click(await screen.findByRole('button', { name: 'Open' }));
    expect(await screen.findByText('Enter the password.')).toBeInTheDocument();
    api.set(SHARED, { status: 423, body: { error: 'This password is not right.', locked: true } });
    await userEvent.type(screen.getByLabelText(/^Password/, { selector: 'input' }), 'wrong one');
    await userEvent.click(screen.getByRole('button', { name: 'Open' }));
    expect(await screen.findByText('This password is not right.')).toBeInTheDocument();
    api.set(SHARED, shared({ every: 1, pass: 'p1' }));
    await userEvent.click(screen.getByRole('button', { name: 'Open' }));
    expect(await screen.findByText('Here now')).toBeInTheDocument();
    await waitFor(() => expect(api.to(SHARED).at(-1)!.body).toMatchObject({ pass: 'p1', again: true }));
  });

  it('tries again when it could not be opened', async () => {
    const api = mockApi({ [SHARED]: { status: 503, body: { error: 'Try again in a minute.' } } });
    open();
    expect(await screen.findByText('Try again in a minute.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(api.to(SHARED)).toHaveLength(2));
    expect(await screen.findByText('Try again in a minute.')).toBeInTheDocument();
    api.set(SHARED, shared({ kpis: [] }));
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { name: 'Live board' })).toBeInTheDocument();
  });

  it('shows on a TV, also straight from the address', async () => {
    mockApi({ [SHARED]: shared() });
    open('/shared/abc?tv');
    await userEvent.click(await screen.findByRole('button', { name: 'Close the TV view' }));
    expect(window.location.search).toBe('');
    await userEvent.click(await screen.findByRole('button', { name: 'TV view' }));
    expect(await screen.findByRole('button', { name: 'Close the TV view' })).toBeInTheDocument();
  });
});
