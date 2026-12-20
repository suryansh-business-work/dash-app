import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, owner } from './fixtures.ts';
import { Notifications } from './Notifications.tsx';
import { choose } from './planner/fixtures.ts';

const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const open = (pushes: unknown, routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [`GET ${API}/m/notifications`]: pushes, [`GET ${API}/m/audiences`]: page([record({ name: 'Regulars' }, { id: 'u1' })]), ...routes });
  renderPage(<Notifications title="Push and pop-ups" />, { definition, session: owner });
  return api;
};

describe('Push and pop-ups', () => {
  it('counts who would get it', async () => {
    const api = open(page([]), { [`POST ${API}/engagement/reach`]: { people: 10, leftOut: 2, withDevice: 6, devices: [{ platform: 'ios', count: 4 }, { platform: 'web', count: 3 }] } });
    expect(await screen.findByText('Make a push notification below first.')).toBeInTheDocument();
    await choose('Audience', 'Regulars');
    await userEvent.click(screen.getByRole('button', { name: 'Count them' }));
    expect(await screen.findByText('2 left out by their own choice')).toBeInTheDocument();
    expect(screen.getByText('4 ios, 3 web')).toBeInTheDocument();
    expect(api.to(`POST ${API}/engagement/reach`)[0]?.body).toEqual({ audience: 'u1', platform: 'all' });
    await choose('Device', 'Browsers', screen.getByRole('button', { name: 'Count them' }).closest('form')!);
    expect(screen.queryByText('4 ios, 3 web')).toBeNull();
  });

  it('sends a test and says who has no device', async () => {
    const api = open(page([record({ title: 'Sale', kind: 'push' }, { id: 'n1' })]), {
      [`POST ${API}/notifications/n1/test`]: { sent: ['a@x.com', 'b@x.com'], leftOut: ['c@x.com'], withoutDevice: ['b@x.com'] },
    });
    await waitFor(() => expect(screen.queryByText('Make a push notification below first.')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Send a test' }));
    expect(await screen.findByText('Pick a push notification')).toBeInTheDocument();
    await choose('Push notification', 'Sale');
    await userEvent.type(screen.getByLabelText('Send it to'), 'a@x.com, b@x.com c@x.com');
    await userEvent.click(screen.getByRole('button', { name: 'Send a test' }));
    expect(await screen.findByText('Sent to a@x.com, b@x.com.')).toBeInTheDocument();
    expect(screen.getByText(/shows only in their inbox: b@x.com/)).toBeInTheDocument();
    expect(screen.getByText(/turned notifications off: c@x.com/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/notifications/n1/test`)[0]?.body).toEqual({ to: ['a@x.com', 'b@x.com', 'c@x.com'] });
    api.set(`POST ${API}/notifications/n1/test`, { sent: [], leftOut: [], withoutDevice: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Send a test' }));
    await waitFor(() => expect(screen.queryByText(/Sent to/)).toBeNull());
  });

  it('says when the list cannot load', async () => {
    open({ status: 500, body: { error: 'Lists are away' } });
    expect((await screen.findAllByText('Lists are away')).length).toBeGreaterThan(0);
  });
});
