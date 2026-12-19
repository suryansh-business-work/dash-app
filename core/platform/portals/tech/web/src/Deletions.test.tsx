import { formatDate, formatDateTime } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { cleanup, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { DeletionDetail, DeletionRow } from './api.ts';
import { AccountDeletions } from './Deletions.tsx';
import { fill, gone, member, options, pick, press, TECH } from './fixtures.ts';

const LIST = `${TECH}/deletions`;
const ONE = `${LIST}/x1`;
const row = (id: string, values: Record<string, unknown>, daysRemaining: number | null): DeletionRow => ({ ...record(values, { id }), daysRemaining });
const waiting = row('x1', { email: 'gone@example.com', name: 'Gita', status: 'pending', channel: 'email', requestedAt: '2026-12-01', scheduledDeleteAt: '2026-12-31', reason: 'Moving on' }, 12);
const due = row('x2', { email: 'late@example.com', status: 'pending', requestedAt: '2026-11-01', scheduledDeleteAt: '2026-12-01' }, 0);
const closed = row('x3', { email: 'old@example.com', status: 'completed', requestedAt: '2026-10-01', completedAt: '2026-11-01', decidedBy: 'olga@acme.com', purgeLog: 'Shop: ticked by olga@acme.com' }, null);
const all = { items: [due, waiting, closed], retentionDays: 30, autoComplete: false, canManage: true };
const ticked = '2026-12-18T10:00:00Z';
const detail: DeletionDetail = {
  request: waiting, canManage: true,
  places: [{ name: 'Shop', done: true, by: 'olga@acme.com', at: ticked }, { name: 'Newsletter', done: false, by: null, at: null }],
  traces: [{ what: 'sign-ins', count: 4 }],
  elsewhere: {
    since: '2026-12-01T10:00:00Z',
    items: [{ portal: 'CRM', list: 'Leads', count: 2, deleted: 1, url: 'https://crm.example.com/o/acme/leads' }, { portal: 'HR', list: 'Applicants', count: 1, deleted: 0, url: null }],
  },
  stays: ['Backups, until they are replaced by newer ones.'],
  history: [{ id: 'h1', what: 'Removed from Shop', by: 'olga@acme.com', at: ticked }],
};
const ready = { ...detail, places: [detail.places[0]!] };
const mock = (routes: Parameters<typeof mockApi>[0]) => mockApi({ [`GET ${LIST}/page`]: { link: null }, ...routes });
const page = (session = options()) => renderPage(<AccountDeletions title="Account deletions" />, session);

/** Opens the request of gone@example.com. */
async function open(session = options()) {
  page(session);
  await userEvent.click(await screen.findByRole('button', { name: 'Open gone@example.com' }));
  const drawer = await screen.findByRole('dialog', { name: 'gone@example.com' });
  await within(drawer).findByText('Places to remove the person from');
  return drawer;
}

describe('Account deletions', () => {
  it('says what other portals keep, since when Tech knows, and what stays', async () => {
    const api = mock({ [`GET ${LIST}`]: all, [`GET ${ONE}`]: detail });
    const drawer = await open();
    const table = within(drawer).getByRole('table', { name: 'Other portals' });
    expect(within(table).getByText('CRM: Leads')).toBeInTheDocument();
    expect(within(table).getByRole('link', { name: 'Open Leads in CRM' })).toHaveAttribute('href', 'https://crm.example.com/o/acme/leads');
    expect(within(table).getAllByRole('link')).toHaveLength(1);
    expect(within(drawer).getByText(new RegExp(`has listened since ${formatDate('2026-12-01T10:00:00Z')}`))).toBeInTheDocument();
    expect(within(drawer).getByText('Backups, until they are replaced by newer ones.')).toBeInTheDocument();
    cleanup();
    window.history.replaceState(null, '', '/');
    api.set(`GET ${ONE}`, { ...detail, elsewhere: { since: null, items: [] } });
    const again = await open();
    expect(within(again).getByText(/Tech starts to listen now/)).toBeInTheDocument();
    expect(within(again).getByText('No portal has told Tech about a record with this address.')).toBeInTheDocument();
  });

  it('puts the page where customers ask online', async () => {
    const api = mock({ [`GET ${LIST}`]: all, [`POST ${LIST}/page`]: {} });
    page();
    expect(await screen.findByText(/prove their address with a code/)).toBeInTheDocument();
    api.set(`GET ${LIST}/page`, { link: { id: 'l1', url: 'https://tech.example.com/s/del', createdAt: ticked } });
    await press(document.body, 'Publish the page');
    expect(await screen.findByText('The deletion page is online.')).toBeInTheDocument();
    expect(await screen.findByRole('link', { name: 'https://tech.example.com/s/del' })).toBeInTheDocument();
    expect(api.to(`POST ${LIST}/page`)).toHaveLength(1);
  });

  it('lists, finds and filters the requests', async () => {
    const api = mock({ [`GET ${LIST}`]: all });
    page();
    const table = await screen.findByRole('table', { name: 'Deletion requests' });
    expect(within(table).getByText('12 days')).toBeInTheDocument();
    expect(within(table).getByText('Due now')).toBeInTheDocument();
    expect(within(table).getByText(formatDate('2026-12-31'))).toBeInTheDocument();
    expect(screen.getByText('Someone closes it')).toBeInTheDocument();
    await pick(document.body, 'Show', 'Deleted');
    expect(screen.queryByText('late@example.com')).not.toBeInTheDocument();
    expect(screen.getByText('old@example.com')).toBeInTheDocument();
    await pick(document.body, 'Show', 'All requests');
    fill(document.body, 'Find a person', 'gita');
    expect(screen.getByText('gone@example.com')).toBeInTheDocument();
    expect(screen.queryByText('old@example.com')).not.toBeInTheDocument();
    fill(document.body, 'Find a person', 'nobody');
    expect(screen.getByText('No request fits.')).toBeInTheDocument();
    expect(api.to(`GET ${LIST}`)).toHaveLength(1);
  });

  it('says when there is none, and when the list does not load', async () => {
    const api = mock({ [`GET ${LIST}`]: { ...all, items: [], autoComplete: true } });
    const { unmount } = page();
    expect(await screen.findByText('No one has asked for their account to be deleted.')).toBeInTheDocument();
    expect(screen.getByText('Closes by itself')).toBeInTheDocument();
    unmount();
    api.set(`GET ${LIST}`, { status: 500, body: { error: 'Security service down' } });
    page();
    expect(await screen.findByText('Security service down')).toBeInTheDocument();
  });

  it('records a request with a checked email', async () => {
    const api = mock({ [`GET ${LIST}`]: all, [`POST ${LIST}`]: { status: 201, body: { request: waiting } } });
    page();
    await screen.findByRole('table', { name: 'Deletion requests' });
    await press(document.body, 'Record a request');
    await press(screen.getByRole('dialog'), 'Cancel');
    await gone();
    await press(document.body, 'Record a request');
    const dialog = screen.getByRole('dialog');
    fill(dialog, 'Email', 'nope');
    await press(dialog, 'Record');
    expect(await within(dialog).findByText('Enter an email address like name@example.com.')).toBeInTheDocument();
    fill(dialog, 'Email', 'Ana@Example.com');
    fill(dialog, 'Name', 'Ana');
    fill(dialog, 'Reason', 'Closing my shop');
    await pick(dialog, 'Asked through', 'Support');
    await press(dialog, 'Record');
    await gone();
    expect(api.to(`POST ${LIST}`)[0]?.body).toEqual({ email: 'ana@example.com', name: 'Ana', reason: 'Closing my shop', channel: 'support' });
  });

  it('ticks a place and takes the tick back', async () => {
    const api = mock({ [`GET ${LIST}`]: all, [`GET ${ONE}`]: detail, [`POST ${ONE}/places`]: {} });
    const drawer = await open();
    expect(within(drawer).getByText(`${formatDateTime(ticked)} · olga@acme.com`, { selector: 'div' })).toBeInTheDocument();
    expect(within(drawer).getByText('Removed from Shop')).toBeInTheDocument();
    expect(within(drawer).getByText(/from every place below: 1 left/)).toBeInTheDocument();
    expect(within(drawer).getByRole('button', { name: 'Mark deleted' })).toBeDisabled();
    await userEvent.click(within(drawer).getByRole('checkbox', { name: 'Newsletter' }));
    expect(await screen.findByText('Gone from Newsletter.')).toBeInTheDocument();
    await waitFor(() => expect(within(drawer).getByRole('checkbox', { name: /Shop/ })).toBeEnabled());
    await userEvent.click(within(drawer).getByRole('checkbox', { name: /Shop/ }));
    await waitFor(() => expect(api.to(`POST ${ONE}/places`).map((c) => c.body)).toEqual([{ place: 'Newsletter', done: true }, { place: 'Shop', done: false }]));
    await press(drawer, 'Close');
    await gone();
  });

  it('closes, moves, rejects and cancels a request', async () => {
    const api = mock({ [`GET ${LIST}`]: all, [`GET ${ONE}`]: ready, [`POST ${ONE}/complete`]: {}, [`PUT ${ONE}/schedule`]: {}, [`POST ${ONE}/reject`]: {}, [`POST ${ONE}/cancel`]: {} });
    const drawer = await open();
    const step = async (button: string, title: string) => {
      await press(drawer, button);
      return screen.findByRole('dialog', { name: title });
    };
    const complete = await step('Mark deleted', 'Mark the account deleted');
    fill(complete, 'What else was removed', 'x'.repeat(8001));
    await press(complete, 'Mark deleted');
    expect(await within(complete).findByText('Use at most 8000 characters.')).toBeInTheDocument();
    fill(complete, 'What else was removed', 'Paper files');
    await press(complete, 'Mark deleted');
    await gone('Mark the account deleted');
    expect(api.to(`POST ${ONE}/complete`)[0]?.body).toEqual({ note: '', purgeLog: 'Paper files' });

    const move = await step('Move the day', 'Move the day');
    expect(within(move).getByLabelText('Delete on')).toHaveValue('2026-12-31');
    await press(move, 'Move');
    expect(await within(move).findByText('Say why, in at most 500 characters.')).toBeInTheDocument();
    fill(move, 'Delete on', '2027-01-15');
    fill(move, 'Why', 'An order is open');
    await press(move, 'Move');
    await gone('Move the day');
    expect(api.to(`PUT ${ONE}/schedule`)[0]?.body).toEqual({ date: '2027-01-15', reason: 'An order is open' });

    const reject = await step('Reject', 'Reject the request');
    await press(reject, 'Reject');
    expect(await within(reject).findByText('Say why the request is rejected.')).toBeInTheDocument();
    await press(reject, 'Cancel');
    await gone('Reject the request');

    const keep = await step('They changed their mind', 'Keep the account');
    await press(keep, 'Keep the account');
    await gone('Keep the account');
    expect(api.to(`POST ${ONE}/cancel`)[0]?.body).toEqual({ note: '' });
  }, 20_000);

  it('lets a member only cancel', async () => {
    mock({ [`GET ${LIST}`]: { ...all, canManage: false }, [`GET ${ONE}`]: { ...detail, places: [], history: [], canManage: false } });
    const drawer = await open(options(member));
    expect(within(drawer).getByText(/owners and admins tick places/)).toBeInTheDocument();
    expect(within(drawer).getByText('No place is set. Owners and admins list them under Settings.')).toBeInTheDocument();
    expect(within(drawer).getByText('Nothing happened yet.')).toBeInTheDocument();
    expect(within(drawer).getByRole('button', { name: 'They changed their mind' })).toBeInTheDocument();
    expect(within(drawer).queryByRole('button', { name: 'Reject' })).not.toBeInTheDocument();
  });

  it('shows what was removed for a closed request, also from a link', async () => {
    mock({ [`GET ${LIST}`]: { ...all, items: [] }, [`GET ${LIST}/x3`]: { ...detail, request: closed } });
    page({ ...options(), path: '/o/acme?request=x3' } as ReturnType<typeof options>);
    const drawer = await screen.findByRole('dialog', { name: 'Deletion request' });
    expect(await within(drawer).findByText('Shop: ticked by olga@acme.com')).toBeInTheDocument();
    expect(within(drawer).getByRole('checkbox', { name: 'Newsletter' })).toBeDisabled();
    expect(within(drawer).queryByText('What to do')).not.toBeInTheDocument();
  });
});
