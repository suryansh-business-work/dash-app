import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { LimitStats } from './api.ts';
import { emptyPage, gone, M, options, press, TECH } from './fixtures.ts';
import { BlockedClients, NEW_RULE, RateLimits, Systems } from './RateLimits.tsx';

const login = record({ name: 'Login', enabled: true, mode: 'enforce', priority: 10, surface: 'all', app: '*', channel: 'all', keyBy: 'ip', algorithm: 'fixed-window', limit: 5, windowSeconds: 60 }, { id: 'r1' });
const rules = { items: [login], total: 1, page: 1, pageSize: 100 };

const STATS = `GET ${TECH}/rate-limits/stats`;
const none = { name: '', requests: 0, refused: 0, watched: 0 };
const quiet: LimitStats = { total: none, hours: [], callers: [], rules: [] };

describe('The limiter at work', () => {
  const second = record({ ...login.values, name: 'Search', enabled: false }, { id: 'r2' });
  const busy: LimitStats = {
    total: { name: '', requests: 400, refused: 30, watched: 2 },
    hours: [{ at: '2026-12-19T09:00:00Z', requests: 400, refused: 30 }],
    callers: [{ name: '203.0.113.7', requests: 90, refused: 30, watched: 0 }],
    rules: [{ name: 'r1', requests: 120, refused: 30, watched: 2 }],
  };
  const routes = { [`GET ${M}/rate-limit-rules`]: { ...rules, items: [login, second] }, [STATS]: busy };

  it('shows the last 24 hours and what each rule stopped', async () => {
    const api = mockApi(routes);
    const { unmount } = renderPage(<RateLimits title="Rate-limit rules" />, options());
    expect(await screen.findByText('7.5%')).toBeInTheDocument();
    expect(screen.getByText(/400 requests, 30 refused/)).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Busiest callers' })).getByText('203.0.113.7')).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Rules' });
    expect(within(within(table).getByText('Login').closest('tr')!).getByText('32 of 120')).toBeInTheDocument();
    expect(within(within(table).getByText('Search').closest('tr')!).getByText('—')).toBeInTheDocument();
    unmount();
    api.set(STATS, quiet);
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    expect(await screen.findByText(/No server has asked the limiter yet/)).toBeInTheDocument();
  });

  it('switches a rule off and on, and deletes one after asking', async () => {
    const api = mockApi({ ...routes, [`POST ${TECH}/rate-limits/rules/r1/switch`]: { rule: login }, [`POST ${TECH}/rate-limits/rules/r2/switch`]: { rule: second }, [`DELETE ${TECH}/rate-limits/rules/r1`]: { status: 204 } });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    await userEvent.click(await screen.findByRole('switch', { name: 'Login is on' }));
    expect(await screen.findByText('The rule is off.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/rate-limits/rules/r1/switch`)[0]?.body).toEqual({ enabled: false, version: login.version });
    await waitFor(() => expect(screen.getByRole('switch', { name: 'Search is on' })).toBeEnabled());
    await userEvent.click(screen.getByRole('switch', { name: 'Search is on' }));
    expect(await screen.findByText('The rule is on.', {}, { timeout: 10_000 })).toBeInTheDocument();
    for (const answer of ['Cancel', 'Delete']) {
      await press(document.body, 'Delete Login');
      await press(await screen.findByRole('dialog'), answer);
      await gone();
    }
    await waitFor(() => expect(api.to(`DELETE ${TECH}/rate-limits/rules/r1`)).toHaveLength(1));
  }, 20_000);

  it('lifts every block after asking', async () => {
    const blocked = ['b1', 'b2'].map((id) => record({ client: id, surface: 'website', status: 'blocked' }, { id }));
    const api = mockApi({ [`GET ${M}/blocked-clients`]: { ...emptyPage, items: blocked, total: 2 }, [`POST ${TECH}/blocked/lift-all`]: { lifted: 2, left: 0 } });
    renderPage(<BlockedClients title="Blocked clients" />, options());
    await screen.findByRole('table', { name: 'Blocked now' });
    for (const answer of ['Cancel', 'Lift all']) {
      await press(document.body, 'Lift all 2');
      await press(await screen.findByRole('dialog'), answer);
      await gone();
    }
    await waitFor(() => expect(api.to(`POST ${TECH}/blocked/lift-all`)).toHaveLength(1));
  });
});

describe('Rate-limit rules', () => {
  it('lists the rules and checks the editor like the server', async () => {
    const api = mockApi({ [STATS]: quiet, [`GET ${M}/rate-limit-rules`]: rules, [`POST ${TECH}/rate-limits/rules`]: { status: 201, body: { rule: login } } });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    expect(await screen.findByText('5 per 60 s by IP address')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New rule' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Name'), 'ab');
    await userEvent.clear(within(dialog).getByLabelText('Burst'));
    await userEvent.type(within(dialog).getByLabelText('Burst'), '5');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    expect(await within(dialog).findByText('Give the rule a name of at least 3 characters.')).toBeInTheDocument();
    expect(within(dialog).getByText('A burst only applies to the token bucket.')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/rate-limits/rules`)).toHaveLength(0);

    await userEvent.type(within(dialog).getByLabelText('Name'), 'c');
    await userEvent.clear(within(dialog).getByLabelText('Burst'));
    await userEvent.type(within(dialog).getByLabelText('Burst'), '0');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Create' }));
    await screen.findByRole('button', { name: 'New rule' });
    expect(api.to(`POST ${TECH}/rate-limits/rules`)[0]?.body).toEqual({ ...NEW_RULE, name: 'abc' });
  });

  it('tests a request and simulates a rule', async () => {
    const api = mockApi({
      [STATS]: quiet,
      [`GET ${M}/rate-limit-rules`]: rules,
      [`POST ${TECH}/rate-limits/test`]: { outcome: 'counted', message: '1 rule(s) count this request.', rules: [{ id: 'r1', name: 'Login', matches: true, exempt: false, key: 'ip:10.0.0.1', mode: 'enforce', skipped: null }] },
      [`POST ${TECH}/rate-limits/simulate`]: { monitor: false, allowed: 1, refused: 1, steps: [
        { at: 0, allowed: true, cooling: false, count: 1, remaining: 0, retryAfter: 0 },
        { at: 1000, allowed: false, cooling: false, count: 2, remaining: 0, retryAfter: 59 },
      ] },
    });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    await userEvent.type(await screen.findByLabelText('IP address'), '10.0.0.1');
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    expect(await screen.findByText('ip:10.0.0.1')).toBeInTheDocument();

    await userEvent.clear(screen.getByLabelText('Request times (ms after the first)'));
    await userEvent.type(screen.getByLabelText('Request times (ms after the first)'), '0, -5');
    await userEvent.click(screen.getByRole('button', { name: 'Simulate' }));
    expect(await screen.findByText('Pick a rule.')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Rule'));
    await userEvent.click(await screen.findByRole('option', { name: 'Login' }));
    await userEvent.click(screen.getByRole('button', { name: 'Simulate' }));
    expect(await screen.findByText('Times run from 0 ms.')).toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText('Request times (ms after the first)'));
    await userEvent.type(screen.getByLabelText('Request times (ms after the first)'), '0 1000');
    await userEvent.click(screen.getByRole('button', { name: 'Simulate' }));
    expect(await screen.findByText('1 allowed, 1 refused.')).toBeInTheDocument();
    expect(screen.getByText('59 s')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/rate-limits/simulate`)[0]?.body).toEqual({ ruleId: 'r1', offsets: [0, 1000] });
  });
});

describe('Systems and blocked clients', () => {
  it('lists the calling systems', async () => {
    mockApi({ [`GET ${TECH}/rate-limits/systems`]: { systems: [{ surface: 'website', app: 'shop', breaches: 3, blocked: 1, ruleCount: 2, requests: 50, refused: 9, lastBlockedAt: null }] } });
    renderPage(<Systems title="Systems" />, options());
    const row = (await screen.findByText('shop')).closest('tr')!;
    expect(within(row).getByText('3')).toBeInTheDocument();
  });

  it('lifts a block', async () => {
    const blocked = record({ client: '10.0.0.1', surface: 'website', app: 'shop', status: 'blocked' }, { id: 'b1' });
    const api = mockApi({
      [`GET ${M}/blocked-clients`]: (call: { query: URLSearchParams }) => (call.query.get('f.status') === 'blocked' ? { ...emptyPage, items: [blocked], total: 1 } : emptyPage),
      [`POST ${TECH}/blocked/b1/lift`]: { client: blocked },
    });
    renderPage(<BlockedClients title="Blocked clients" />, options());
    const table = await screen.findByRole('table', { name: 'Blocked now' });
    await userEvent.click(within(table).getByRole('button', { name: 'Lift' }));
    expect(api.to(`POST ${TECH}/blocked/b1/lift`)).toHaveLength(1);
  });
});

describe('Rate limits: every state', () => {
  const RULES = `GET ${M}/rate-limit-rules`;
  const fail = { status: 500, body: { error: 'The limiter is unavailable.' } };

  it('shows each page’s load failure', async () => {
    mockApi({ [STATS]: quiet, [RULES]: fail, [`GET ${TECH}/rate-limits/systems`]: fail, [`GET ${M}/blocked-clients`]: fail });
    for (const page of [<RateLimits key="r" title="Rate-limit rules" />, <Systems key="s" title="Systems" />, <BlockedClients key="b" title="Blocked clients" />]) {
      const { unmount } = renderPage(page, options());
      expect(await screen.findByText('The limiter is unavailable.')).toBeInTheDocument();
      unmount();
    }
  });

  it('says when there are no rules', async () => {
    mockApi({ [STATS]: quiet, [RULES]: emptyPage });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    expect(await screen.findByText('No rules yet: nothing is limited.')).toBeInTheDocument();
  });

  it('shows a rule with nothing set, and saves it with the defaults filled in', async () => {
    const bare = record({}, { id: 'r2', version: 4 });
    const monitor = record({ name: 'Search', enabled: false, mode: 'monitor', priority: 5, surface: 'website', app: '', channel: 'rest', keyBy: 'cookie', limit: 9, windowSeconds: 1 }, { id: 'r3' });
    const api = mockApi({ [STATS]: quiet, [RULES]: { ...emptyPage, items: [bare, monitor] }, [`PUT ${TECH}/rate-limits/rules/r2`]: { rule: bare } });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    const table = await screen.findByRole('table', { name: 'Rules' });
    const search = within(table).getByText('Search').closest('tr')!;
    expect(within(search).getByRole('switch')).not.toBeChecked();
    expect(within(search).getByText('Monitor')).toBeInTheDocument();
    expect(within(search).getByText('website · * · rest')).toBeInTheDocument();
    expect(within(search).getByText('9 per 1 s by cookie')).toBeInTheDocument();
    const rows = within(table).getAllByRole('row');
    expect(within(rows[1]!).getAllByText('—')).toHaveLength(2);

    await userEvent.click(within(rows[1]!).getByRole('button', { name: /^Edit/ }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Everything' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${TECH}/rate-limits/rules/r2`)).toHaveLength(1));
    expect(api.to(`PUT ${TECH}/rate-limits/rules/r2`)[0]?.body).toEqual({ ...NEW_RULE, name: 'Everything', version: 4 });
  });

  it('edits every part of a rule and shows the server’s field problems', async () => {
    const full = record({
      name: 'Login', description: 'Slow down guessing', enabled: true, mode: 'enforce', priority: 10, surface: 'website', app: 'shop', channel: 'rest',
      audience: 'anonymous', operations: '', operationType: 'all', paths: '/login', methods: ['post'], keyBy: 'ip', algorithm: 'token-bucket',
      limit: 5, windowSeconds: 60, burst: 2, blockSeconds: 30, exemptRoles: ['owner'], exemptIps: '10.0.0.1', message: 'Wait a minute.', notifyTeam: true,
    }, { id: 'r1', version: 2 });
    const api = mockApi({
      [STATS]: quiet,
      [RULES]: { ...emptyPage, items: [full] },
      [`PUT ${TECH}/rate-limits/rules/r1`]: { status: 422, body: { error: 'Check the rule.', fields: { operations: 'Unknown operation.', paths: 'Bad path.', message: 'Too rude.' } } },
    });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    await userEvent.click(await screen.findByRole('button', { name: 'Edit Login' }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Edit Login')).toBeInTheDocument();
    for (const name of ['Which requests it covers', 'Counting and blocking', 'Description and messages']) await userEvent.click(within(dialog).getByRole('button', { name }));
    await userEvent.click(within(dialog).getByRole('switch', { name: 'On' }));
    await userEvent.click(within(dialog).getByRole('switch', { name: 'Notify the team' }));
    await userEvent.click(within(dialog).getByLabelText('Mode'));
    await userEvent.click(await screen.findByRole('option', { name: 'Monitor only' }));
    await userEvent.click(within(dialog).getByLabelText('Methods'));
    await userEvent.click(await screen.findByRole('option', { name: 'GET' }));
    await userEvent.keyboard('{Escape}');
    const native = within(dialog).getByLabelText('Methods').parentElement!.querySelector('input')!;
    fireEvent.change(native, { target: { value: 'put' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Unknown operation.')).toBeInTheDocument();
    expect(within(dialog).getByText('Bad path.')).toBeInTheDocument();
    expect(within(dialog).getByText('Too rude.')).toBeInTheDocument();
    expect(api.to(`PUT ${TECH}/rate-limits/rules/r1`)[0]?.body).toMatchObject({ enabled: false, notifyTeam: false, mode: 'monitor', methods: ['put'], burst: 2, version: 2 });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('shows skipped and monitored rules, an empty trace and a failed test', async () => {
    const api = mockApi({
      [STATS]: quiet,
      [RULES]: rules,
      [`POST ${TECH}/rate-limits/test`]: { outcome: 'counted', message: 'Counted.', rules: [
        { id: 'r1', name: 'Login', matches: false, exempt: false, key: null, mode: 'enforce', skipped: 'Another path.' },
        { id: 'r2', name: 'Search', matches: true, exempt: false, key: 'ip:1', mode: 'monitor', skipped: null },
      ] },
    });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    fireEvent.change(await screen.findByLabelText('Path'), { target: { value: '/search' } });
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    const trace = await screen.findByRole('table', { name: 'Rule trace' });
    expect(within(trace).getByText('Skipped')).toBeInTheDocument();
    expect(within(trace).getByText('Another path.')).toBeInTheDocument();
    expect(within(trace).getByText('Counts (monitor)')).toBeInTheDocument();
    expect(api.to(`POST ${TECH}/rate-limits/test`)[0]?.body).toMatchObject({ path: '/search', roles: [] });
    api.set(`POST ${TECH}/rate-limits/test`, { outcome: 'off', message: 'Rate limiting is off.', rules: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    expect(await screen.findByText('Rate limiting is off.')).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'Rule trace' })).not.toBeInTheDocument();
    api.set(`POST ${TECH}/rate-limits/test`, { status: 500, body: { error: 'Tester down.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Test' }));
    expect(await screen.findByText('Tester down.')).toBeInTheDocument();
  });

  it('simulates a monitored rule with a cool-off, and shows a failed simulation', async () => {
    const api = mockApi({
      [STATS]: quiet,
      [RULES]: rules,
      [`POST ${TECH}/rate-limits/simulate`]: { monitor: true, allowed: 0, refused: 1, steps: [{ at: 0, allowed: false, cooling: true, count: 1, remaining: 0, retryAfter: 30 }] },
    });
    renderPage(<RateLimits title="Rate-limit rules" />, options());
    await userEvent.click(await screen.findByLabelText('Rule'));
    await userEvent.click(await screen.findByRole('option', { name: 'Login' }));
    await userEvent.click(screen.getByRole('button', { name: 'Simulate' }));
    expect(await screen.findByText('0 allowed, 1 refused (monitor mode: nobody is actually blocked).')).toBeInTheDocument();
    expect(screen.getByText('Cooling off')).toBeInTheDocument();
    api.set(`POST ${TECH}/rate-limits/simulate`, { status: 404, body: { error: 'That rule is gone.' } });
    await userEvent.click(screen.getByRole('button', { name: 'Simulate' }));
    expect(await screen.findByText('That rule is gone.')).toBeInTheDocument();
  });

  it('says when there are no systems, and dates the last block', async () => {
    mockApi({ [`GET ${TECH}/rate-limits/systems`]: { systems: [] } });
    const { unmount } = renderPage(<Systems title="Systems" />, options());
    expect(await screen.findByText('No system has asked the limiter, has a rule of its own or a blocked client yet.')).toBeInTheDocument();
    unmount();
    mockApi({ [`GET ${TECH}/rate-limits/systems`]: { systems: [{ surface: 'api', app: 'partners', breaches: 1, blocked: 0, ruleCount: 1, requests: 0, refused: 0, lastBlockedAt: '2026-12-12T10:00:00Z' }] } });
    renderPage(<Systems title="Systems" />, options());
    const row = (await screen.findByText('partners')).closest('tr')!;
    expect(within(row).queryByText('—')).not.toBeInTheDocument();
  });

  it('says when nobody is blocked, shows how long a block lasts, and a failed lift', async () => {
    const timed = record({ client: '10.0.0.2', surface: 'api', app: '', status: 'blocked', expiresAt: '2026-12-12T11:00:00Z' }, { id: 'b2' });
    const api = mockApi({ [`GET ${M}/blocked-clients`]: emptyPage, [`POST ${TECH}/blocked/b2/lift`]: { status: 409, body: { error: 'Already lifted.' } } });
    const { unmount } = renderPage(<BlockedClients title="Blocked clients" />, options());
    expect(await screen.findByText('Nobody is blocked.')).toBeInTheDocument();
    unmount();
    api.set(`GET ${M}/blocked-clients`, (call: { query: URLSearchParams }) => (call.query.get('f.status') === 'blocked' ? { ...emptyPage, items: [timed], total: 1 } : emptyPage));
    renderPage(<BlockedClients title="Blocked clients" />, options());
    const table = await screen.findByRole('table', { name: 'Blocked now' });
    expect(within(table).getByText('api · —')).toBeInTheDocument();
    expect(within(table).getByText(/^Until /)).not.toHaveTextContent('Until lifted');
    await userEvent.click(within(table).getByRole('button', { name: 'Lift' }));
    expect(await screen.findByText('Already lifted.')).toBeInTheDocument();
  });
});
