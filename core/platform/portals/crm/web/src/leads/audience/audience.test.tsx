import { checkForm, mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { CRM, definition, M, member, owner } from '../../fixtures.ts';
import { AudiencePage, combined, QUICK } from './AudiencePage.tsx';
import type { AudienceRow, BroadcastCheck, BroadcastDetail, Safety } from './api.ts';
import { sendSchema } from '../../schemas.ts';
import { BulkSends, BulkSendsPage, SafetyPanel } from './BulkSends.tsx';

const row = (id: string, name: string, over: Partial<AudienceRow> = {}): AudienceRow => ({
  id, name, phone: '+91 98765 43210', whatsapp: null, email: null, stage: 'new', stageName: 'New', city: 'Pune', area: null, leadType: 'business',
  tags: ['vip'], aiTags: ['coffee'], leftOut: false, replied: false, createdAt: '2026-12-01T00:00:00Z', ...over,
});
const facets = { fields: [
  { key: 'city', label: 'City', kind: 'text' },
  { key: 'tags', label: 'Tags', kind: 'list', options: [{ value: 'vip', label: 'vip', count: 1 }] },
  { key: 'replied', label: 'Replied', kind: 'boolean' },
] };
const lists = { items: [
  { id: 'l1', name: 'Hot', description: 'Warm leads', kind: 'manual', filter: null, count: 2, sendable: 2 },
  { id: 'l2', name: 'Pune', description: '', kind: 'filter', filter: { match: 'ALL', rules: [{ field: 'city', op: 'contains', value: 'pune' }], groups: [] }, count: 1, sendable: 1 },
] };
const base = {
  [`GET ${CRM}/audience/stats`]: { total: 2, replied: 1, converted: 0, optedOut: 0, sendable: 2 },
  [`GET ${CRM}/audience/facets`]: facets,
  [`GET ${CRM}/audience/lists`]: lists,
  [`POST ${CRM}/audience/table`]: { items: [row('a', 'Blue Cafe'), row('b', 'Red Cafe', { leftOut: true })], total: 30, page: 1, pageSize: 25 },
  [`POST ${CRM}/audience/count`]: { count: 1, sendable: 1 },
};

describe('audience filter helpers', () => {
  it('joins the quick chips with the drawer rules', () => {
    expect(combined(null, [])).toBeNull();
    const chips = combined(null, ['replied']);
    expect(chips?.rules).toEqual([QUICK[0]!.rule]);
    const both = combined({ match: 'ANY', rules: [{ field: 'city', op: 'contains', value: 'pune' }], groups: [] }, ['email']);
    expect(both?.match).toBe('ALL');
    expect(both?.groups[0]).toEqual({ match: 'ANY', rules: [{ field: 'city', op: 'contains', value: 'pune' }] });
  });

  it('checks a new send', () => {
    expect(checkForm(sendSchema, { name: '', channel: 'email', subject: '', message: '', audienceType: 'any' }).errors).toEqual({ name: 'Give the send a name.', message: 'Write a message first.', subject: 'Add a subject for an email send.' });
    expect(checkForm(sendSchema, { name: 'x'.repeat(121), channel: 'sms', subject: '', message: 'Hi', audienceType: 'any' }).errors).toEqual({ name: 'Keep the name under 120 characters.' });
  });
});

describe('Audience › Leads', () => {
  it('shows the stats and table, filters by chips and search, and edits ticked leads', async () => {
    const api = mockApi({ ...base, [`POST ${CRM}/audience/bulk`]: { changed: 1, failed: 0 } });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    const table = await screen.findByRole('table', { name: 'Audience' });
    expect(within(table).getAllByText('vip')).toHaveLength(2);
    expect(within(table).getAllByText('coffee')).toHaveLength(2);
    expect(within(table).getByRole('columnheader', { name: 'AI tags' })).toBeInTheDocument();
    expect(within(table).getByRole('columnheader', { name: 'Country' })).toBeInTheDocument();
    expect(screen.getByText('Reachable')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Clean data' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Replied' }));
    await waitFor(() => expect((api.calls.at(-1)?.body as { filter: { rules: unknown[] } }).filter.rules).toEqual([{ field: 'replied', op: 'is_true' }]));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Blue Cafe' }));
    expect(screen.getByText('1 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Edit' }));
    await userEvent.type(screen.getByLabelText('Add tags'), 'spring, menu');
    await userEvent.click(screen.getByRole('button', { name: 'Apply' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/audience/bulk`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/audience/bulk`)[0]!.body).toEqual({ ids: ['a'], edit: { addTags: ['spring', 'menu'], removeTags: [], addLists: [], campaign: '' } });
  });

  it('selects all matching and lets an owner delete and clean', async () => {
    const api = mockApi({ ...base, [`POST ${CRM}/audience/bulk-delete`]: { deleted: 30 }, [`POST ${CRM}/audience/clean`]: { removedInvalid: 1, removedDuplicates: 2, remaining: 27 } });
    renderPage(<AudiencePage title="Audience" />, { session: owner, definition });
    await screen.findByRole('table', { name: 'Audience' });
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select this page' }));
    await userEvent.click(screen.getByRole('button', { name: 'Select all 30 matching' }));
    expect(screen.getByText('30 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/audience/bulk-delete`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/audience/bulk-delete`)[0]!.body).toMatchObject({ q: '' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Clean data' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Clean data' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/audience/clean`)).toHaveLength(1));
  });

  it('ticks a range with shift and sends the picked leads as a new list', async () => {
    const api = mockApi({
      ...base,
      [`POST ${CRM}/audience/table`]: { items: [row('a', 'Blue Cafe'), row('b', 'Red Cafe'), row('c', 'Green Cafe')], total: 3, page: 1, pageSize: 25 },
      [`POST ${CRM}/audience/lists`]: { id: 'l9', name: 'Send now', description: '', kind: 'manual', filter: null, count: 0, sendable: 0 },
      [`POST ${CRM}/audience/bulk`]: { changed: 3, failed: 0 },
      [`POST ${M}/broadcasts`]: draft,
    });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    expect(await screen.findByRole('link', { name: 'New lead' })).toHaveAttribute('href', '/o/acme/leads/new');
    expect(screen.getByRole('link', { name: 'Import' })).toHaveAttribute('href', '/o/acme/import');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Select Blue Cafe' }));
    const user = userEvent.setup();
    await user.keyboard('{Shift>}');
    await user.click(screen.getByRole('checkbox', { name: 'Select Green Cafe' }));
    await user.keyboard('{/Shift}');
    expect(screen.getByText('3 selected')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    const dialog = await screen.findByRole('dialog');
    expect(api.to(`POST ${CRM}/audience/bulk`)[0]!.body).toEqual({ ids: ['a', 'b', 'c'], edit: { addLists: ['l9'] } });
    expect(within(dialog).getByRole('combobox', { name: 'Saved list' })).toHaveTextContent('Send now');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Spring');
    await userEvent.type(within(dialog).getByLabelText('Message'), 'Hi');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save draft' }));
    await waitFor(() => expect(api.to(`POST ${M}/broadcasts`)).toHaveLength(1));
    expect(api.to(`POST ${M}/broadcasts`)[0]!.body).toMatchObject({ values: { name: 'Spring', audienceList: 'l9', status: 'draft' } });
  });

  it('builds a filter in the drawer, with AI, and shows the live count', async () => {
    const api = mockApi({ ...base, [`POST ${CRM}/audience/ai-filter`]: { filter: { match: 'ALL', rules: [{ field: 'city', op: 'contains', value: 'pune' }], groups: [] }, count: 1 } });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await screen.findByRole('table', { name: 'Audience' });
    await userEvent.click(screen.getByRole('button', { name: 'Filter' }));
    const drawer = await screen.findByRole('dialog', { name: 'Filter leads' });
    await userEvent.type(within(drawer).getByLabelText('Ask AI'), 'cafes in Pune');
    await userEvent.click(within(drawer).getByRole('button', { name: 'Build filter' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/audience/ai-filter`)).toHaveLength(1));
    expect(await within(drawer).findByText('1 leads match')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Apply' }));
    expect(await screen.findByText(/Filter: /)).toBeInTheDocument();
  });

  it('opens a contact with its AI insight', async () => {
    const api = mockApi({
      ...base,
      [`GET ${CRM}/audience/insight/a`]: { insight: null, aiTags: ['coffee'], confidence: 0.8, taggedAt: null },
      [`POST ${CRM}/audience/insight/a`]: { summary: 'A busy cafe.', intent: 'Curious', nextStep: 'Call', reply: '', at: '', by: '' },
    });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Blue Cafe' }));
    const drawer = await screen.findByRole('dialog', { name: 'Blue Cafe' });
    expect(within(drawer).getByText('City: Pune')).toBeInTheDocument();
    await userEvent.click(within(drawer).getByRole('tab', { name: 'Insight' }));
    api.set(`GET ${CRM}/audience/insight/a`, { insight: { summary: 'A busy cafe.', intent: 'Curious', nextStep: 'Call', reply: '', at: '', by: '' }, aiTags: [], confidence: null, taggedAt: null });
    await userEvent.click(within(drawer).getByRole('button', { name: 'Ask AI' }));
    expect(await within(drawer).findByText('A busy cafe.')).toBeInTheDocument();
  });
});

describe('Audience › Lists', () => {
  it('lists, creates, keeps an AI suggestion and deletes', async () => {
    const api = mockApi({
      ...base,
      [`POST ${CRM}/audience/lists`]: lists.items[0],
      [`POST ${CRM}/audience/ai-lists`]: { items: [{ name: 'Replied', description: 'They answered', kind: 'ai', filter: { match: 'ALL', rules: [{ field: 'replied', op: 'is_true' }], groups: [] }, count: 1, sendable: 1 }] },
      [`DELETE ${CRM}/audience/lists/l1`]: { status: 204 },
    });
    renderPage(<AudiencePage title="Audience" />, { session: member, definition, path: '/?selectedtab=lists' });
    const table = await screen.findByRole('table', { name: 'Lists' });
    expect(within(table).getByText('By hand')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Suggest lists with AI' }));
    const suggested = await screen.findByLabelText('Suggested lists');
    await userEvent.click(within(suggested).getByRole('button', { name: 'Keep' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save list' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/audience/lists`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/audience/lists`)[0]!.body).toMatchObject({ name: 'Replied', kind: 'ai' });
    await userEvent.click(within(table).getAllByRole('button', { name: 'Delete' })[0]!);
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(api.to(`DELETE ${CRM}/audience/lists/l1`)).toHaveLength(1));
  });

  it('refuses a list without a name', async () => {
    const api = mockApi(base);
    renderPage(<AudiencePage title="Audience" />, { session: member, definition, path: '/?selectedtab=lists' });
    await userEvent.click(await screen.findByRole('button', { name: 'New list' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Save list' }));
    expect(await screen.findByText('Give the list a name.')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/audience/lists`)).toHaveLength(0);
  });
});

const draft = record({ name: 'Spring menu', channel: 'whatsapp', status: 'draft', message: 'Hi {{ first_name }}' }, { id: 'b1' });
const detail = (state: string, actions: string[]): BroadcastDetail => ({
  broadcast: { ...draft, values: { ...draft.values, status: state } }, state, actions, daysLeft: 2, perDay: 60, allPaused: false,
  counters: { total: 100, sent: 40, pending: 60, paused: 0, sending: 0, failed: 1, skipped: 2, cancelled: 0, delivered: 0, replied: 3, optedOut: 1 },
});
const check: BroadcastCheck = {
  matched: 3, eligible: 2, skipped: { 'do-not-contact': 1 }, strangers: 2, perDay: 60, days: 1, warnings: ['MOSTLY_STRANGERS'], problem: null, maxRecipients: 10000,
  samples: [{ lead: 'a', name: 'Blue Cafe', recipient: '+91 98765 43210', subject: '', body: 'Hi Blue' }],
};

describe('Bulk sends', () => {
  it('starts a draft only after the box is ticked', async () => {
    const api = mockApi({
      [`GET ${M}/broadcasts`]: { items: [draft], total: 1 },
      [`GET ${CRM}/broadcasts/b1/detail`]: detail('draft', ['start', 'cancel']),
      [`POST ${CRM}/broadcasts/b1/check`]: check,
      [`POST ${CRM}/broadcasts/b1/status`]: { broadcast: draft, result: { queued: 2 } },
    });
    renderPage(<BulkSends lists={[]} />, { session: member, definition });
    await userEvent.click(await screen.findByRole('button', { name: 'Spring menu' }));
    const drawer = await screen.findByRole('dialog', { name: 'Bulk send' });
    expect(await within(drawer).findByText(/2 of 3 matching leads get this message/)).toBeInTheDocument();
    expect(within(drawer).getByText('Left out — Left out or asked to stop: 1')).toBeInTheDocument();
    expect(within(drawer).getByText(/Most recipients never heard from you/)).toBeInTheDocument();
    const start = within(drawer).getByRole('button', { name: 'Start' });
    expect(start).toBeDisabled();
    await userEvent.click(within(drawer).getByRole('checkbox', { name: /These people agreed to hear from us/ }));
    await userEvent.click(start);
    await waitFor(() => expect(api.to(`POST ${CRM}/broadcasts/b1/status`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/broadcasts/b1/status`)[0]!.body).toEqual({ action: 'start', agree: true });
  });

  it('shows a running send with counters, pauses it and records an opt-out', async () => {
    const api = mockApi({
      [`GET ${M}/broadcasts`]: { items: [{ ...draft, values: { ...draft.values, status: 'running', total: 100, sent: 40 } }], total: 1 },
      [`GET ${CRM}/broadcasts/b1/detail`]: detail('running', ['pause', 'cancel']),
      [`GET ${CRM}/broadcasts/b1/recipients`]: { items: [{ lead: 'a', recipient: '+91 98765 43210', status: 'sent', error: null, doneAt: null, outcome: null }], total: 1, page: 1, pageSize: 25 },
      [`POST ${CRM}/broadcasts/b1/status`]: { broadcast: draft, result: { paused: 60 } },
      [`POST ${CRM}/broadcasts/b1/recipients/a/outcome`]: { replied: 3, optedOut: 2 },
    });
    renderPage(<BulkSends lists={[]} />, { session: member, definition });
    expect(within(await screen.findByRole('table', { name: 'Bulk sends' })).getByText('Running')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Spring menu' }));
    const drawer = await screen.findByRole('dialog', { name: 'Bulk send' });
    expect(await within(drawer).findByText('Days left')).toBeInTheDocument();
    expect(within(drawer).getByText('At 60 a day.', { exact: false })).toBeTruthy();
    await userEvent.click(within(drawer).getByRole('button', { name: 'Opted out' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/broadcasts/b1/recipients/a/outcome`)).toHaveLength(1));
    await userEvent.click(within(drawer).getByRole('button', { name: 'Pause' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/broadcasts/b1/status`)[0]!.body).toEqual({ action: 'pause', agree: false }));
  });

  it('creates a draft with an AI-written message', async () => {
    const api = mockApi({
      [`GET ${M}/broadcasts`]: { items: [], total: 0 },
      [`GET ${CRM}/audience/lists`]: lists,
      [`POST ${CRM}/broadcasts-write`]: { subject: '', message: 'Hi {{ first_name }}, tasting on Friday.', warnings: [] },
      [`POST ${M}/broadcasts`]: draft,
    });
    renderPage(<BulkSendsPage title="Broadcasts" />, { session: member, definition });
    expect(await screen.findByText('No bulk sends yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New bulk send' }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save draft' }));
    expect(await within(dialog).findByText('Give the send a name.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Tasting');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Writing help and attachment' }));
    await userEvent.type(within(dialog).getByLabelText('What is it for?'), 'Invite to the tasting');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Write with AI' }));
    await waitFor(() => expect(within(dialog).getByLabelText('Message')).toHaveValue('Hi {{ first_name }}, tasting on Friday.'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save draft' }));
    await waitFor(() => expect(api.to(`POST ${M}/broadcasts`)).toHaveLength(1));
    expect(api.to(`POST ${M}/broadcasts`)[0]!.body).toMatchObject({ values: { name: 'Tasting', channel: 'whatsapp', status: 'draft' } });
  });
});

const safety: Safety = {
  policy: { dailyCap: 60, hourlyCap: 0, minGapSeconds: 45, maxGapSeconds: 120, quietStart: '21:00', quietEnd: '09:00', utcOffsetMinutes: 330, paused: false, version: 2 },
  autoPause: true, highOptOut: 0.05, minSentForRate: 20,
  status: { sentToday: 5, sentThisHour: 1, failedToday: 0, pending: 10, nextSendAt: null, quietNow: true },
};

describe('Safety', () => {
  it('lets an owner save caps, gaps and quiet hours, and pause all', async () => {
    const api = mockApi({ [`GET ${CRM}/broadcast-safety`]: safety, [`PUT ${CRM}/broadcast-safety`]: safety, [`POST ${CRM}/broadcast-safety/pause-all`]: { paused: true } });
    renderPage(<SafetyPanel />, { session: owner, definition });
    expect(await screen.findByText('Quiet hours now: sending waits until they end.')).toBeInTheDocument();
    const daily = screen.getByLabelText('Most a day');
    await userEvent.clear(daily);
    await userEvent.type(daily, '30');
    const min = screen.getByLabelText('Shortest gap (seconds)');
    await userEvent.clear(min);
    await userEvent.type(min, '500');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Use at most the longest gap.')).toBeInTheDocument();
    await userEvent.clear(min);
    await userEvent.type(min, '30');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/broadcast-safety`)).toHaveLength(1));
    expect(api.to(`PUT ${CRM}/broadcast-safety`)[0]!.body).toMatchObject({ dailyCap: 30, minGapSeconds: 30, version: 2, autoPause: true });
    await userEvent.click(screen.getByRole('switch', { name: 'Pause all bulk sends' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/broadcast-safety/pause-all`)[0]!.body).toEqual({ on: true }));
  });

  it('shows a member the settings read-only', async () => {
    mockApi({ [`GET ${CRM}/broadcast-safety`]: safety });
    renderPage(<SafetyPanel />, { session: member, definition });
    expect(await screen.findByText('Only an owner or admin can change these.')).toBeInTheDocument();
    expect(screen.getByLabelText('Most a day')).toBeDisabled();
  });
});
