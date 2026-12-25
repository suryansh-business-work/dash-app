import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Alerts, AlertsBell, type AlertsAnswer } from './Alerts.tsx';
import { API, definition, member } from './fixtures.ts';
import { choose } from './planner/fixtures.ts';

const at = '2026-12-18T10:00:00Z';
const answer: AlertsAnswer = {
  days: 7, new: 1,
  kinds: [{ id: 'post-failed', label: 'Posts that were not published', on: true }, { id: 'inbox', label: 'New in the social inbox', on: true }, { id: 'task', label: 'Your tasks that are due', on: false }],
  items: [
    { id: 'post-failed:p1', kind: 'post-failed', title: 'Launch', detail: 'Too long', at, section: 'posts', query: '?post=p1', new: true },
    { id: 'inbox:i1', kind: 'inbox', title: 'Asha', detail: '', at, section: 'inbox', query: '', new: false },
  ],
};

it('shows what needs somebody, with the page to open', async () => {
  const api = mockApi({ [`GET ${API}/alerts`]: { status: 500, body: { error: 'Down' } }, [`PUT ${API}/alerts`]: answer });
  renderPage(<Alerts title="Alerts" />, { definition, session: member });
  expect(await screen.findByText('Down')).toBeInTheDocument();
  api.set(`GET ${API}/alerts`, answer);
  await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
  expect(await screen.findByText('Launch (new)')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Open Launch' })).toHaveAttribute('href', '/o/acme/posts?post=p1');
  await choose('Show', 'New in the social inbox');
  expect(screen.queryByText('Launch (new)')).not.toBeInTheDocument();
  await choose('Show', 'Your tasks that are due');
  expect(screen.getByText(/Nothing here/)).toBeInTheDocument();

  await userEvent.click(screen.getByLabelText('New in the social inbox'));
  await waitFor(() => expect(api.to(`PUT ${API}/alerts`).at(-1)?.body).toEqual({ off: ['inbox', 'task'] }));
  await waitFor(() => expect(screen.getByLabelText('Your tasks that are due')).toBeEnabled());
  await userEvent.click(screen.getByLabelText('Your tasks that are due'));
  await waitFor(() => expect(api.to(`PUT ${API}/alerts`).at(-1)?.body).toEqual({ off: [] }));

  api.set(`GET ${API}/alerts`, { ...answer, new: 0, items: [] });
  await waitFor(() => expect(screen.getByRole('button', { name: 'Mark all as seen' })).toBeEnabled());
  await userEvent.click(screen.getByRole('button', { name: 'Mark all as seen' }));
  await waitFor(() => expect(api.to(`PUT ${API}/alerts`).at(-1)?.body).toEqual({ seenAt: at }));
  expect(await screen.findByText(/You have seen everything/)).toBeInTheDocument();
});

it('rings in the header of every page, and the page of alerts follows what was seen there', async () => {
  const api = mockApi({ [`GET ${API}/alerts`]: answer, [`PUT ${API}/alerts`]: answer });
  renderPage(<><AlertsBell /><Alerts title="Alerts" /></>, { definition, session: member });
  await userEvent.click(await screen.findByRole('button', { name: 'Alerts, 1 new' }));
  const panel = within(await screen.findByRole('dialog', { name: 'Alerts' }));
  expect(panel.getByRole('link', { name: /^Launch \(new\)\s*Not published: Too long/ })).toHaveAttribute('href', '/o/acme/posts?post=p1');
  expect(panel.getByRole('link', { name: /^Asha\s*New message ·/ })).toHaveAttribute('href', '/o/acme/inbox');
  expect(panel.getByRole('link', { name: 'See all notifications' })).toHaveAttribute('href', '/o/acme/alerts');
  api.set(`GET ${API}/alerts`, { ...answer, new: 0 });
  await userEvent.click(panel.getByRole('button', { name: 'Mark all as seen' }));
  await waitFor(() => expect(api.to(`PUT ${API}/alerts`).at(-1)?.body).toEqual({ seenAt: at }));
  expect(await screen.findByText(/You have seen everything/)).toBeInTheDocument();
});
