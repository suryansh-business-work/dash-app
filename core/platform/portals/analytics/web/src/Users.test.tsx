import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { UsersAnswer } from './api.ts';
import { API, eventList, listed, profile, show, window2 } from './fixtures.ts';
import { Users } from './Users.tsx';

const users: UsersAnswer = {
  window: window2,
  total: 1,
  users: [{ actor: 'u-1', signedIn: true, events: 5, sessions: 1, firstSeenAt: '2026-12-01T10:00:00Z', lastSeenAt: '2026-12-02T10:00:00Z', lastPlatform: 'web' }],
  truncated: false,
};

describe('Users', () => {
  it('searches people and opens a profile', async () => {
    const api = mockApi({ [`GET ${API}/users`]: users, [`GET ${API}/users/u-1`]: profile, [`GET ${API}/event-list`]: eventList([listed()]) });
    show(<Users title="Users" />);
    await userEvent.type(screen.getByLabelText('Find a person'), 'u-');
    await waitFor(() => expect(api.calls.at(-1)?.query.get('q')).toBe('u-'));
    await userEvent.click(await screen.findByRole('button', { name: 'u-1' }));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('purchase')).toBeInTheDocument();
    expect(within(dialog).getByText('India')).toBeInTheDocument();
    expect(api.to(`GET ${API}/users/u-1`)[0]?.query.has('offset')).toBe(true);
  });

  it('shows who somebody is when the organization keeps names', async () => {
    const known = { name: 'Asha Rao', email: 'asha@shop.test', phone: '' };
    mockApi({
      [`GET ${API}/users`]: { ...users, total: 2, users: [{ ...users.users[0]!, known }, { ...users.users[0]!, actor: 'u-2', known: { name: '', email: 'b@shop.test', phone: '+91 98765 43210' } }] },
      [`GET ${API}/users/u-1`]: { ...profile, known },
      [`GET ${API}/event-list`]: eventList([]),
    });
    show(<Users title="Users" />);
    expect(await screen.findByText('u-1 · asha@shop.test')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'u-2' })).toBeInTheDocument();
    expect(screen.getByText('b@shop.test · +91 98765 43210')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Asha Rao' }));
    const dialog = await screen.findByRole('dialog', { name: 'Asha Rao' });
    expect(within(dialog).getByText('asha@shop.test')).toBeInTheDocument();
    expect(within(dialog).getByText('u-1')).toBeInTheDocument();
  });

  it('says when nobody matches', async () => {
    mockApi({ [`GET ${API}/users`]: { ...users, total: 0, users: [] } });
    show(<Users title="Users" />);
    expect(await screen.findByText('Nobody in this period.')).toBeInTheDocument();
  });

  it('says how many people it left out, and closes a profile with gaps', async () => {
    const bare = { ...users.users[0]!, lastPlatform: '' };
    mockApi({
      [`GET ${API}/users`]: { ...users, total: 1200, users: [bare] },
      [`GET ${API}/users/u-1`]: { ...profile, facts: null },
      [`GET ${API}/event-list`]: eventList([]),
    });
    show(<Users title="Users" />);
    expect(await screen.findByText(/^The latest 1 of 1.200$/)).toBeInTheDocument();
    expect(screen.getByRole('cell', { name: '—' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'u-1' }));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('Nothing in the last year.')).toBeInTheDocument();
    expect(within(dialog).queryByText('First seen')).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('says when nobody matches a search', async () => {
    const api = mockApi({ [`GET ${API}/users`]: { ...users, total: 0, users: [] } });
    show(<Users title="Users" />);
    await userEvent.type(screen.getByLabelText('Find a person'), 'zz');
    expect(await screen.findByText('Nobody matches.')).toBeInTheDocument();
    expect(api.calls.at(-1)?.query.get('q')).toBe('zz');
  });
});
