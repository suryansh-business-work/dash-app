import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PortalApp } from '../PortalApp.tsx';
import { definition, session } from '../test/fixtures.ts';
import { mockApi, renderPage } from '../testing.tsx';
import { BellPage } from './Bell.tsx';

const at = '2026-12-18T10:00:00Z';
const PATH = '/api/o/acme/bell';
const leave = { id: 'n1', title: 'Leave approved', detail: 'From 20 December', at, unread: true, href: 'https://hr.example/o/acme/leave' };
const ticket = { id: 'n2', title: 'Ticket 12 is yours', detail: '', at, unread: false, href: 'https://support.example/o/acme' };
const some = { items: [leave, ticket], unread: 1 };

const opens = (path: string) => {
  window.history.pushState({}, '', path);
  return render(<PortalApp definition={definition} custom={{ header: () => <b>own part</b> }} />);
};

describe('The bell of all portals', () => {
  it('stands in the header of every portal and opens the page with all of them', async () => {
    const api = mockApi({ 'GET /api/session': { ...session, bell: true }, [`GET ${PATH}`]: some, [`POST ${PATH}/read`]: { items: [], unread: 0 } });
    opens('/o/acme/deals');
    await userEvent.click(await screen.findByRole('button', { name: 'Notifications, 1 new' }));
    expect(screen.getByText('own part')).toBeInTheDocument();
    const panel = within(await screen.findByRole('dialog', { name: 'Notifications' }));
    fireEvent.click(panel.getByRole('link', { name: /Leave approved/ }));
    await waitFor(() => expect(api.to(`POST ${PATH}/read`).at(-1)?.body).toEqual({ id: 'n1' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Notifications, 1 new' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Notifications' })).getByRole('button', { name: 'Mark all as seen' }));
    await waitFor(() => expect(api.to(`POST ${PATH}/read`).at(-1)?.body).toEqual({}));
    await userEvent.click(screen.getByRole('link', { name: 'See all notifications' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Notifications' })).toBeInTheDocument();
    expect(window.location.pathname).toBe('/o/acme/my-notifications');
  });

  it('is not there where the server has none, nor is its page', async () => {
    mockApi({ 'GET /api/session': session });
    opens('/o/acme/my-notifications');
    await waitFor(() => expect(window.location.pathname).toBe('/o/acme'));
    expect(screen.queryByRole('button', { name: /^Notifications/ })).toBeNull();
  });
});

describe('The page with all notices', () => {
  it('lists them, and marks one, one that is opened, or all as seen', async () => {
    const api = mockApi({ [`GET ${PATH}`]: some, [`POST ${PATH}/read`]: { items: [], unread: 0 } });
    renderPage(<BellPage />);
    const link = await screen.findByRole('link', { name: 'Leave approved (new)' });
    expect(link).toHaveAttribute('href', leave.href);
    const read = () => api.to(`POST ${PATH}/read`);
    fireEvent.click(link);
    await waitFor(() => expect(read()).toHaveLength(1));
    fireEvent.click(screen.getByRole('link', { name: 'Ticket 12 is yours' }));
    const one = screen.getByRole('button', { name: 'Mark as seen' });
    await waitFor(() => expect(one).toBeEnabled());
    await userEvent.click(one);
    await waitFor(() => expect(read()).toHaveLength(2));
    expect(read().map((c) => c.body)).toEqual([{ id: 'n1' }, { id: 'n1' }]);
    api.set(`POST ${PATH}/read`, { status: 503, body: { error: 'Try again in a moment.' } });
    const all = screen.getByRole('button', { name: 'Mark all as seen' });
    await waitFor(() => expect(all).toBeEnabled());
    await userEvent.click(all);
    expect(await screen.findByText('Try again in a moment.')).toBeInTheDocument();
  });

  it('says when there are none, and when they cannot be loaded', async () => {
    const api = mockApi({ [`GET ${PATH}`]: { status: 503, body: { error: 'Not now.' } } });
    renderPage(<BellPage />);
    expect(await screen.findByText('Not now.')).toBeInTheDocument();
    api.set(`GET ${PATH}`, { items: [], unread: 0 });
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText(/^Nothing new/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Mark all as seen' })).toBeNull();
  });
});
