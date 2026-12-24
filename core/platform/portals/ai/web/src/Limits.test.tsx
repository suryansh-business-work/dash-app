import { mockApi, record, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { LimitsOverview, MyLimit, PersonUsage } from './api.ts';
import { allowance, API, budget, call, callDetail, days, FAILED, group, member, show, totals } from './fixtures.ts';
import { Limits } from './Limits.tsx';

const mine = (over: Partial<MyLimit> = {}): MyLimit => ({
  allowance: allowance(), usedText: '$4.20', limitText: '$5.00', period: '2026-12', resetsAt: '2026-12-31T18:30:00Z', enabled: true, requests: [], budget: { state: 'ok', resetsAt: '2026-12-31T18:30:00Z' }, ...over,
});
const overview = (over: Partial<LimitsOverview> = {}): LimitsOverview => ({
  settings: { enabled: true, period: 'month', defaultPersonUsd: 5, defaultPersonTokens: null, defaultChannelUsd: 5, exemptFeatures: [], emailAdmins: true, emailPeople: true, alertEmails: [], utcOffsetMinutes: 330, keepCallsDays: 180, keepTexts: false },
  budget: budget(), period: '2026-12', periodStart: '2026-11-30T18:30:00Z', resetsAt: '2026-12-31T18:30:00Z',
  channels: [allowance({ scope: 'channel', key: 'web', state: 'ok', percent: 10, usedUsd: 0.5 })],
  apps: [allowance({ scope: 'app', key: 'crm', limitUsd: null, state: 'blocked', percent: 0 })],
  people: [allowance(), allowance({ key: 'dev@acme.com', state: 'ok', percent: 1, usedUsd: 0.05 })],
  counts: { near: 1, reached: 0, blocked: 1 }, pendingRequests: 2, totals: totals(), subscriptions: totals({ costUsd: 1.1 }), unpricedModels: [],
  ...over,
});

const staff = { items: [{ email: 'ravi@acme.com', name: 'Ravi Kumar', role: 'member' }] };
const pickRavi = async (picker: HTMLElement) => {
  await userEvent.click(picker);
  await userEvent.click(await screen.findByRole('option', { name: /Ravi Kumar/ }));
};
const usage = (over: Partial<PersonUsage> = {}): PersonUsage => ({
  rangeDays: 30, name: 'Asha Rao', allowance: allowance(), usedText: '$4.20', limitText: '$5.00', resetsAt: '2026-12-31T18:30:00Z', totals: totals({ calls: 12 }), daily: days(),
  byFeature: [group('Support reply')], byModel: [group('gpt-4o-mini')], byApp: [group('crm')],
  requests: [record({ requestedUsd: 7.5, reason: 'A report for the board', status: 'approved' }, { id: 'q1' })], latest: [call()], ...over,
});

describe('Usage and limits', () => {
  it('shows a member their own allowance only', async () => {
    const api = mockApi({ [`GET ${API}/limits/me`]: mine() });
    show(<Limits title="Usage and limits" />, { session: member });
    expect(await screen.findByText('$4.20 of $5.00')).toBeInTheDocument();
    expect(screen.getByText('Nearly used')).toBeInTheDocument();
    expect(api.to(`GET ${API}/limits`)).toHaveLength(0);
    expect(screen.queryByRole('button', { name: 'Set a limit' })).not.toBeInTheDocument();
  });

  it('tells a member that the budget of the organization is used up', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine({ budget: { state: 'reached', resetsAt: '2026-12-31T18:30:00Z' } }) });
    show(<Limits title="Usage and limits" />, { session: member });
    expect(await screen.findByText(/^The AI budget of your organization for this month is used up/)).toBeInTheDocument();
  });

  it('shows admins the budget and reads the page again when it changes', async () => {
    const api = mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(), [`POST ${API}/limits/budget`]: budget({ limitUsd: 30 }) });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change the budget' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`GET ${API}/limits`)).toHaveLength(2));
  });

  it('checks a request for more and sends it', async () => {
    const api = mockApi({ [`GET ${API}/limits/me`]: mine(), [`POST ${API}/limit-requests`]: record({ status: 'pending' }) });
    show(<Limits title="Usage and limits" />, { session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'Ask for more' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText(/What it is for/), 'short');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send request' }));
    expect(await within(dialog).findByText('Enter an amount in USD')).toBeInTheDocument();
    expect(within(dialog).getByText('Say what you need it for in at least 10 characters')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Extra USD/), '7.5');
    await userEvent.type(within(dialog).getByLabelText(/What it is for/), ' and a report for the board');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send request' }));
    expect(api.to(`POST ${API}/limit-requests`)[0]?.body).toEqual({ amountUsd: 7.5, reason: 'short and a report for the board' });
  });

  it('holds a second request while one waits', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine({ requests: [record({ status: 'pending' })] }) });
    show(<Limits title="Usage and limits" />, { session: member });
    expect(await screen.findByText('You already have a request waiting for an answer.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask for more' })).toBeDisabled();
  });

  it('lists people, channels and apps for admins, but not their own allowance to change', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine({ allowance: allowance({ key: 'dev@acme.com' }) }), [`GET ${API}/limits`]: overview() });
    show(<Limits title="Usage and limits" />);
    const people = await screen.findByRole('table', { name: 'People' });
    expect(within(people).getByRole('button', { name: 'Change asha@acme.com' })).toBeInTheDocument();
    expect(within(people).getByText('Your own')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Apps (1)' }));
    expect(screen.getByRole('table', { name: 'Apps' })).toHaveTextContent('Switched off');
    expect(screen.getByText('Requests waiting').nextSibling).toHaveTextContent('2');
  });

  it('lets a platform admin change their own allowance', async () => {
    const platform = sessionAs('ai', 'admin', 'dev@acme.com', true);
    mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview() });
    show(<Limits title="Usage and limits" />, { session: platform });
    const people = await screen.findByRole('table', { name: 'People' });
    expect(within(people).getByRole('button', { name: 'Change dev@acme.com' })).toBeInTheDocument();
  });

  it('checks and sets a limit for a new person', async () => {
    const api = mockApi({
      [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(),
      [`POST ${API}/limits/set`]: allowance({ key: 'ravi@acme.com', limitUsd: 20, custom: true }), [`GET ${API}/staff`]: staff,
    });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Set a limit' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('USD per period'), '-1');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter who or what the limit is for.')).toBeInTheDocument();
    const person = within(dialog).getByRole('combobox', { name: /Person/ });
    await pickRavi(person);
    await userEvent.clear(person);
    await pickRavi(person);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter 0 or more.')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('USD per period'));
    await userEvent.type(within(dialog).getByLabelText('USD per period'), '20');
    await userEvent.type(within(dialog).getByLabelText('Tokens per period'), '1.5');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter a whole number of 1 or more.')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Tokens per period'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(api.to(`POST ${API}/limits/set`)[0]?.body).toEqual({ scope: 'person', target: 'ravi@acme.com', limitUsd: 20, limitTokens: null, unlimited: false, note: '' });
  });

  it('gives extra this period and switches an app back on', async () => {
    const api = mockApi({
      [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(),
      [`POST ${API}/limits/extra`]: allowance(), [`POST ${API}/limits/block`]: allowance({ scope: 'app', key: 'crm' }),
    });
    show(<Limits title="Usage and limits" />);
    const people = await screen.findByRole('table', { name: 'People' });
    await userEvent.click(within(people).getByRole('button', { name: 'Change asha@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Give extra this period' }));
    const dialog = screen.getByRole('dialog', { name: 'Give asha@acme.com extra this period' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Enter an amount.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText(/Extra USD/), '3');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(api.to(`POST ${API}/limits/extra`)[0]?.body).toEqual({ scope: 'person', target: 'asha@acme.com', amountUsd: 3, note: '' });

    await userEvent.click(screen.getByRole('tab', { name: 'Apps (1)' }));
    await userEvent.click(screen.getByRole('button', { name: 'Change crm' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Switch AI on' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Switch on' }));
    expect(api.to(`POST ${API}/limits/block`)[0]?.body).toEqual({ scope: 'app', target: 'crm', blocked: false, note: '' });
  });

  it('shows a refusal from the server in the dialog', async () => {
    mockApi({
      [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(),
      [`POST ${API}/limits/set`]: { status: 403, body: { error: 'You cannot change your own AI allowance. Ask another admin.' } },
    });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(within(await screen.findByRole('table', { name: 'People' })).getByRole('button', { name: 'Change asha@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Set limit' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('You cannot change your own AI allowance. Ask another admin.')).toBeInTheDocument();
  });

  it('shows a member a used-up token limit, that limits are off, and why the last request was declined', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine({
      enabled: false,
      allowance: allowance({ limitUsd: null, limitTokens: 1000, percent: 120, state: 'reached' }),
      requests: [record({ status: 'approved' }), record({ status: 'rejected', decisionNote: '' })],
    }) });
    show(<Limits title="Usage and limits" />, { session: member });
    expect(await screen.findByText('$4.20 of 1,000 tokens')).toBeInTheDocument();
    expect(screen.getByText('Limits are switched off: nobody is stopped.')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: '120% used' })).toHaveAttribute('aria-valuenow', '100');
    expect(screen.getByText('Your last request was declined: no reason given')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Ask for more' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('shows both limits, the reason for a decline, and no bar without a limit', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine({
      allowance: allowance({ limitTokens: 1000, percent: 50, state: 'ok' }),
      requests: [record({ status: 'rejected', decisionNote: 'Budget is spent' })],
    }) });
    const first = show(<Limits title="Usage and limits" />, { session: member });
    expect(await screen.findByText('$4.20 of $5.00 / 1,000 tokens')).toBeInTheDocument();
    expect(screen.getByText('Your last request was declined: Budget is spent')).toBeInTheDocument();
    first.unmount();
    mockApi({ [`GET ${API}/limits/me`]: mine({ allowance: allowance({ limitUsd: null, state: 'unlimited', percent: 0 }) }) });
    show(<Limits title="Usage and limits" />, { session: member });
    expect(await screen.findByText('$4.20 of No limit')).toBeInTheDocument();
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
  });

  it('shows failed loads of the own allowance and of the overview', async () => {
    mockApi({ [`GET ${API}/limits/me`]: FAILED, [`GET ${API}/limits`]: FAILED });
    show(<Limits title="Usage and limits" />);
    expect(await screen.findAllByRole('button', { name: 'Try again' })).toHaveLength(2);
  });

  it('says when limits are off, names channels, shows notes and empty lists', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview({
      settings: { ...overview().settings, enabled: false },
      channels: [allowance({ scope: 'channel', key: 'web', state: 'ok', percent: 10, note: 'The website' }), allowance({ scope: 'channel', key: 'kiosk', state: 'ok', percent: 10 })],
      people: [allowance({ note: 'Support lead' })],
      apps: [],
    }) });
    show(<Limits title="Usage and limits" />);
    expect(await screen.findByText('Limits are switched off in Settings: usage is counted but nobody is stopped.')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'People' })).toHaveTextContent('Support lead');
    await userEvent.click(screen.getByRole('tab', { name: 'Channels' }));
    const channels = screen.getByRole('table', { name: 'Channels' });
    expect(within(channels).getByText('Web')).toBeInTheDocument();
    expect(within(channels).getByText('kiosk')).toBeInTheDocument();
    expect(within(channels).getByText('The website')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Apps (0)' }));
    expect(screen.getByText('Nobody has used AI in this period yet.')).toBeInTheDocument();
  });

  it('sets no limit for a channel, after looking at an app', async () => {
    const api = mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(), [`POST ${API}/limits/set`]: allowance() });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Set a limit' }));
    const dialog = screen.getByRole('dialog', { name: 'Set a limit' });
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'For' }));
    await userEvent.click(screen.getByRole('option', { name: 'An app' }));
    await userEvent.type(within(dialog).getByLabelText('App or portal id'), 'crm');
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'For' }));
    await userEvent.click(screen.getByRole('option', { name: 'A channel' }));
    await userEvent.click(within(dialog).getByRole('combobox', { name: 'Channel' }));
    await userEvent.click(screen.getByRole('option', { name: 'Mobile app' }));
    await userEvent.click(within(dialog).getByRole('switch', { name: 'No limit' }));
    expect(within(dialog).queryByLabelText('USD per period')).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Note'), 'App launch');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(api.to(`POST ${API}/limits/set`)[0]?.body).toEqual({ scope: 'channel', target: 'mobile', limitUsd: null, limitTokens: null, unlimited: true, note: 'App launch' });
  });

  it('starts a custom limit from what is set, without the extra', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview({
      people: [allowance({ custom: true, limitUsd: 8, bonusUsd: 3, limitTokens: 500, note: 'VIP' }), allowance({ key: 'ravi@acme.com', custom: true, limitUsd: null, state: 'unlimited' })],
    }) });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change asha@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Set limit' }));
    let dialog = screen.getByRole('dialog', { name: 'Limit for asha@acme.com' });
    expect(within(dialog).getByLabelText('USD per period')).toHaveValue('5');
    expect(within(dialog).getByLabelText('Tokens per period')).toHaveValue('500');
    expect(within(dialog).getByLabelText('Note')).toHaveValue('VIP');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Change ravi@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Set limit' }));
    dialog = screen.getByRole('dialog', { name: 'Limit for ravi@acme.com' });
    expect(within(dialog).getByRole('switch', { name: 'No limit' })).toBeChecked();
  });

  it('switches AI off for a person with a note', async () => {
    const api = mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(), [`POST ${API}/limits/block`]: allowance({ state: 'blocked' }) });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change asha@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Switch AI off' }));
    const dialog = screen.getByRole('dialog', { name: 'Switch off AI for asha@acme.com?' });
    expect(within(dialog).getByText('Every call is refused until it is switched on again, whatever is left of the limit.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Note'), 'Abuse report');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Switch off' }));
    expect(api.to(`POST ${API}/limits/block`)[0]?.body).toEqual({ scope: 'person', target: 'asha@acme.com', blocked: true, note: 'Abuse report' });
  });

  it('goes back to the default, and gives extra with a note', async () => {
    const api = mockApi({
      [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview({ people: [allowance({ custom: true })] }),
      [`POST ${API}/limits/reset`]: allowance(), [`POST ${API}/limits/extra`]: allowance(),
    });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change asha@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Back to the default' }));
    const dialog = screen.getByRole('dialog', { name: 'Back to the default for asha@acme.com?' });
    expect(within(dialog).getByText(/The custom limit and this period's extra go/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Use the default' }));
    expect(api.to(`POST ${API}/limits/reset`)[0]?.body).toEqual({ scope: 'person', target: 'asha@acme.com' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Change asha@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Give extra this period' }));
    const extra = screen.getByRole('dialog', { name: 'Give asha@acme.com extra this period' });
    await userEvent.type(within(extra).getByLabelText(/Extra USD/), '2');
    await userEvent.type(within(extra).getByLabelText('Note'), 'Launch week');
    await userEvent.click(within(extra).getByRole('button', { name: 'Save' }));
    expect(api.to(`POST ${API}/limits/extra`)[0]?.body).toEqual({ scope: 'person', target: 'asha@acme.com', amountUsd: 2, note: 'Launch week' });
  });

  it('closes the change menu without picking', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview() });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Change asha@acme.com' }));
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('opens what one person used, for a period, with their latest calls and a change to their limit', async () => {
    const api = mockApi({
      [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(), [`GET ${API}/limits/person`]: usage(),
      [`GET ${API}/calls/u1`]: callDetail(), [`POST ${API}/limits/extra`]: allowance(),
    });
    show(<Limits title="Usage and limits" />);
    await userEvent.click(await screen.findByRole('button', { name: 'asha@acme.com' }));
    const drawer = screen.getByRole('dialog', { name: /asha@acme\.com/ });
    expect(await within(drawer).findByText('Asha Rao')).toBeInTheDocument();
    expect(within(drawer).getByRole('table', { name: 'Requests of this person' })).toHaveTextContent('Given');
    expect(within(drawer).getByRole('table', { name: 'This person by app' })).toHaveTextContent('crm');
    await userEvent.click(within(drawer).getByRole('button', { name: '7 days' }));
    await waitFor(() => expect(api.to(`GET ${API}/limits/person`).at(-1)?.query.toString()).toBe('email=asha%40acme.com&days=7'));
    await userEvent.click(within(within(drawer).getByRole('table', { name: 'Latest calls of this person' })).getByText('Support reply'));
    expect(await screen.findByText('iPhone')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog', { name: /Model call/ })).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));

    await userEvent.click(within(drawer).getByRole('button', { name: 'Change asha@acme.com' }));
    await userEvent.click(screen.getByRole('menuitem', { name: 'Give extra this period' }));
    const dialog = screen.getByRole('dialog', { name: 'Give asha@acme.com extra this period' });
    await userEvent.type(within(dialog).getByLabelText(/Extra USD/), '3');
    const before = api.to(`GET ${API}/limits/person`).length;
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`GET ${API}/limits/person`).length).toBeGreaterThan(before));
    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('finds somebody who used nothing yet', async () => {
    mockApi({
      [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(), [`GET ${API}/staff`]: staff,
      [`GET ${API}/limits/person`]: usage({ name: 'Ravi Kumar', allowance: allowance({ key: 'ravi@acme.com', usedUsd: 0, percent: 0, state: 'ok' }), requests: [], latest: [] }),
    });
    show(<Limits title="Usage and limits" />);
    await pickRavi(await screen.findByRole('combobox', { name: 'Find a person' }));
    const drawer = await screen.findByRole('dialog', { name: /ravi@acme\.com/ });
    expect(await within(drawer).findByText('Never asked for more.')).toBeInTheDocument();
  });

  it('does not let an admin change their own limit from their own page', async () => {
    mockApi({ [`GET ${API}/limits/me`]: mine(), [`GET ${API}/limits`]: overview(), [`GET ${API}/limits/person`]: usage({ allowance: allowance({ key: 'dev@acme.com' }) }) });
    show(<Limits title="Usage and limits" />, { query: '?person=dev@acme.com' });
    expect(await within(await screen.findByRole('dialog')).findByText('Your own')).toBeInTheDocument();
  });
});
