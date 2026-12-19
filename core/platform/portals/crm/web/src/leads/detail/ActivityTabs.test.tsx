import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { CampaignsTab, reminderUrgency, RemindersTab } from './ActivityTabs.tsx';
import type { Reminder } from './tabsApi.ts';

vi.setConfig({ testTimeout: 30_000 });

const L = `${CRM}/leads/l1`;
const summary = { campaigns: 2, messages: 3, sent: 3, delivered: 2, opened: 1, failed: 1, queued: 0 };

/** The toasts the page asked for (the toast host shows one at a time, so later ones wait their turn). */
let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => window.removeEventListener('dashapp:notify', onToast));
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

describe('Campaigns tab', () => {
  it('shows deleted broadcasts, events without a subject and failures', async () => {
    mockApi({
      [`GET ${L}/campaigns`]: {
        items: [
          { id: 'b1', name: 'Old promo', channel: null, status: null, deleted: true, counts: {}, events: [
            { id: 'e1', event: 'failed', status: 'failed', channel: null, recipient: 'asha@blue.in', subject: null, error: 'Mailbox full', at: '2026-12-01T10:00:00Z' },
            { id: 'e2', event: 'queued', status: 'queued', channel: 'whatsapp', recipient: null, subject: null, error: null, at: '2026-12-01T10:00:00Z' },
          ] },
          { id: 'b2', name: 'New promo', channel: 'email', status: 'sending', deleted: false, counts: {}, events: [
            { id: 'e3', event: 'delivered', status: 'ok', channel: 'email', recipient: null, subject: 'Hello', error: null, at: '2026-12-01T10:00:00Z' },
          ] },
        ],
        summary,
      },
    });
    renderPage(<CampaignsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByRole('heading', { name: 'Old promo' })).toBeInTheDocument();
    expect(screen.getAllByText('This broadcast was deleted.')).toHaveLength(1);
    expect(screen.getByText('asha@blue.in')).toBeInTheDocument();
    expect(screen.getByText('Mailbox full')).toBeInTheDocument();
    expect(screen.getByText('whatsapp')).toBeInTheDocument();
    expect(screen.getByText(/^whatsapp · /)).toBeInTheDocument();
    expect(screen.getByText('sending')).toBeInTheDocument();
    expect(screen.getByText('Hello')).toBeInTheDocument();
    expect(screen.getByText('Queued')).toBeInTheDocument();
  });

  it('tells a Marketing campaign from a broadcast, with how often it was opened and clicked', async () => {
    const message = (id: string, over: Record<string, unknown>) => ({ id, event: 'clicked', status: 'delivered', channel: 'email', recipient: `${id}@blue.in`, subject: null, error: null, at: '2026-12-01T10:00:00Z', ...over });
    mockApi({
      [`GET ${L}/campaigns`]: {
        items: [
          { id: 'm1', source: 'marketing', name: 'Spring menu', channel: 'email', status: null, deleted: false, counts: {}, events: [message('e1', { opens: 3, clicks: 1 }), message('e2', { event: 'opened', opens: 1, clicks: 0 })] },
          { id: 'b1', source: 'crm', name: 'Offer', channel: 'email', status: null, deleted: false, counts: {}, events: [message('e3', { event: 'sent' })] },
        ],
        summary: { ...summary, clicked: 1 },
      },
    });
    renderPage(<CampaignsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByRole('heading', { name: 'Spring menu' })).toBeInTheDocument();
    expect(screen.getAllByText('Marketing campaign')).toHaveLength(1);
    expect(screen.getAllByText('Clicked')).toHaveLength(2);
    expect(screen.getByText(/ · opened 3 times, clicked once$/)).toBeInTheDocument();
    expect(screen.getByText(/ · opened once$/)).toBeInTheDocument();
  });

  it('says when the lead was in no broadcast', async () => {
    mockApi({ [`GET ${L}/campaigns`]: { items: [], summary } });
    renderPage(<CampaignsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('No campaigns yet')).toBeInTheDocument();
  });

  it('shows a failed load', async () => {
    mockApi({ [`GET ${L}/campaigns`]: { status: 500, body: { error: 'Campaigns are down.' } } });
    renderPage(<CampaignsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Campaigns are down.')).toBeInTheDocument();
  });

  it('filters by channel, pages through campaigns and shows outcomes', async () => {
    const camp = (id: string, over: Record<string, unknown> = {}) => ({ id, name: `Promo ${id}`, channel: 'email', status: null, deleted: false, counts: {}, events: [], ...over });
    const full = {
      campaigns: 25, messages: 30, sent: 20, delivered: 18, opened: 5, failed: 2, queued: 0, clicked: 4, unsubscribed: 1, conversions: 2, revenue: 1500,
      lastAt: '2026-12-01T10:00:00Z', byChannel: [{ channel: 'email', count: 20 }, { channel: 'telegram', count: 5 }],
    };
    const api = mockApi({
      [`GET ${L}/campaigns`]: (call: { query: URLSearchParams }) => {
        if (call.query.get('channel') === 'telegram') return { items: [], total: 0, summary: full };
        if (call.query.get('page') === '2') return { items: [camp('p2', { name: 'Second page promo' })], total: 25, summary: full };
        return {
          items: [
            camp('c1', { outcome: 'replied', converted: true, lastAt: '2026-12-02T10:00:00Z' }),
            camp('c2', { channel: 'telegram', outcome: 'opted-out' }),
          ],
          total: 25, summary: full,
        };
      },
    });
    renderPage(<CampaignsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByRole('heading', { name: 'Promo c1' })).toBeInTheDocument();
    expect(screen.getByText('25% of sent')).toBeInTheDocument();
    expect(screen.getByText('20% of sent')).toBeInTheDocument();
    expect(screen.getByText('Replied')).toBeInTheDocument();
    expect(screen.getByText('Converted')).toBeInTheDocument();
    expect(screen.getAllByText('Unsubscribed').length).toBeGreaterThan(1);
    expect(screen.getByText(/^Last message /)).toBeInTheDocument();
    expect(screen.getByText('Telegram')).toBeInTheDocument();
    const channels = screen.getByRole('group', { name: 'Channel' });
    expect(within(channels).getByText('All (25)')).toBeInTheDocument();
    expect(within(channels).getByText('Email (20)')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Go to next page' }));
    expect(await screen.findByRole('heading', { name: 'Second page promo' })).toBeInTheDocument();
    expect(api.to(`GET ${L}/campaigns`).at(-1)!.query.get('page')).toBe('2');

    fireEvent.click(within(screen.getByRole('group', { name: 'Channel' })).getByText('Telegram (5)'));
    expect(await screen.findByText('No campaigns on this channel')).toBeInTheDocument();
    const last = api.to(`GET ${L}/campaigns`).at(-1)!;
    expect(last.query.get('channel')).toBe('telegram');
    expect(last.query.get('page')).toBeNull();

    fireEvent.click(within(screen.getByRole('group', { name: 'Channel' })).getByText('All (25)'));
    expect(await screen.findByRole('heading', { name: 'Promo c1' })).toBeInTheDocument();
    expect(api.to(`GET ${L}/campaigns`).at(-1)!.query.get('channel')).toBeNull();
  });

  it('leaves the open rate out when nothing was sent, and says clicks are not tracked', async () => {
    mockApi({ [`GET ${L}/campaigns`]: { items: [{ id: 'b1', name: 'Draft', channel: null, status: null, deleted: false, counts: {}, events: [] }], summary: { ...summary, sent: 0, clicked: null } } });
    renderPage(<CampaignsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByRole('heading', { name: 'Draft' })).toBeInTheDocument();
    expect(screen.getByText('Not tracked')).toBeInTheDocument();
    expect(screen.queryByText(/% of sent$/)).not.toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'Channel' })).not.toBeInTheDocument();
  });
});

describe('reminder urgency', () => {
  const now = Date.parse('2026-12-13T12:00:00Z');
  it('is done, undated, overdue, due soon or upcoming', () => {
    expect(reminderUrgency({ status: 'done', dueAt: '' }, now)).toEqual({ label: 'Done', tone: 'neutral' });
    expect(reminderUrgency({ status: 'pending', dueAt: 'soon' }, now)).toEqual({ label: 'No date', tone: 'neutral' });
    expect(reminderUrgency({ status: 'pending', dueAt: '2026-12-12T12:00:00Z' }, now)).toEqual({ label: 'Overdue', tone: 'bad' });
    expect(reminderUrgency({ status: 'pending', dueAt: '2026-12-13T20:00:00Z' }, now)).toEqual({ label: 'Due soon', tone: 'warn' });
    expect(reminderUrgency({ status: 'pending', dueAt: '2026-12-20T12:00:00Z' }, now)).toEqual({ label: 'Upcoming', tone: 'good' });
    expect(reminderUrgency({ status: 'pending', dueAt: '2999-01-01T00:00:00Z' }).label).toBe('Upcoming');
  });
});

const rem = (over: Partial<Reminder> = {}): Reminder => ({
  id: 'r1', kind: 'reminder', entityType: 'business', lead: 'l1', leadName: 'Blue Cafe', title: 'Call back', dueAt: '2999-12-20T10:00:00Z', notes: '',
  status: 'pending', assignedTo: '', createdBy: 'sam@acme.com', createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:00:00Z', version: 1, ...over,
});

describe('Reminders tab', () => {
  it('adds, edits, toggles and deletes reminders', async () => {
    const api = mockApi({
      [`GET ${CRM}/reminders`]: { items: [rem(), rem({ id: 'r2', title: 'Send deck', status: 'done', notes: 'Use the new deck', assignedTo: 'sam@acme.com', dueAt: '' })] },
      [`POST ${CRM}/reminders`]: rem({ id: 'r3' }),
      [`PUT ${CRM}/reminders/r1`]: rem(),
      [`POST ${CRM}/reminders/r1/toggle`]: rem({ status: 'done' }),
      [`POST ${CRM}/reminders/r2/toggle`]: rem({ id: 'r2', status: 'pending' }),
      [`DELETE ${CRM}/reminders/r1`]: { ok: true },
    });
    renderPage(<RemindersTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Call back')).toBeInTheDocument();
    expect(api.to(`GET ${CRM}/reminders`)[0]!.query.get('lead')).toBe('l1');
    expect(screen.getByText('Use the new deck')).toBeInTheDocument();
    expect(screen.getByText(/· sam@acme\.com$/)).toBeInTheDocument();
    expect(screen.getByText('Done')).toBeInTheDocument();
    expect(screen.getByText('Upcoming')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('checkbox', { name: 'Mark "Call back" done' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/reminders/r1/toggle`)).toHaveLength(1));
    await toasted('Marked done.');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Mark "Send deck" pending' }));
    await toasted('Marked pending.');

    await userEvent.click(screen.getByRole('button', { name: 'Add reminder' }));
    let dialog = await screen.findByRole('dialog', { name: 'Add reminder' });
    fireEvent.change(within(dialog).getByLabelText(/^Title/), { target: { value: 'Visit' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/reminders`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/reminders`)[0]!.body).toMatchObject({ title: 'Visit', lead: 'l1' });
    await toasted('Reminder added.');

    await userEvent.click(screen.getByRole('button', { name: 'Edit "Call back"' }));
    dialog = await screen.findByRole('dialog', { name: 'Edit reminder' });
    expect(within(dialog).getByLabelText(/^Title/)).toHaveValue('Call back');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/reminders/r1`)).toHaveLength(1));
    await toasted('Reminder saved.');

    await userEvent.click(screen.getByRole('button', { name: 'Edit "Call back"' }));
    dialog = await screen.findByRole('dialog', { name: 'Edit reminder' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit reminder' })).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Delete "Call back"' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${CRM}/reminders/r1`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Delete "Call back"' }));
    expect(await screen.findByText('"Call back" will be removed.')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${CRM}/reminders/r1`)).toHaveLength(1));
    await toasted('Reminder deleted.');
  });

  it('shows why a change failed', async () => {
    mockApi({
      [`GET ${CRM}/reminders`]: { items: [rem()] },
      [`POST ${CRM}/reminders/r1/toggle`]: { status: 409, body: { error: 'Someone changed it.' } },
      [`DELETE ${CRM}/reminders/r1`]: () => { throw 'offline'; },
    });
    renderPage(<RemindersTab leadId="l1" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('checkbox', { name: 'Mark "Call back" done' }));
    await toasted('Someone changed it.');
    await userEvent.click(screen.getByRole('button', { name: 'Delete "Call back"' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await toasted('Saving failed');
  });

  it('says when there are none, and shows a failed load', async () => {
    mockApi({ [`GET ${CRM}/reminders`]: { items: [] } });
    const first = renderPage(<RemindersTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('No reminders for this lead yet.')).toBeInTheDocument();
    first.unmount();
    mockApi({ [`GET ${CRM}/reminders`]: { status: 500, body: { error: 'Reminders are down.' } } });
    renderPage(<RemindersTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Reminders are down.')).toBeInTheDocument();
  });
});
