import { dates } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Board } from './api.ts';
import { compared, Dashboard, long } from './Dashboard.tsx';
import { agent, API, definition, lastQuery, rows, stubEvents, T } from './fixtures.ts';
import { linkedFilters } from './QueueTable.tsx';
import { Tickets } from './Tickets.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const empty = { onTime: 0, due: 0, replied: 0, firstReplyMinutes: null, solvingMinutes: null, rated: 0, satisfied: 0 };
const board: Board = {
  from: '2026-12-01', to: '2026-12-02', days: 2,
  now: [{ id: 'open', label: 'Open tickets', hint: 'Open, or waiting for the customer', value: 4, section: 'tickets', filters: { status: 'open,waiting-on-customer' } }],
  period: [
    { id: 'opened', label: 'Tickets opened', hint: '', value: 7, before: 5, section: 'tickets', filters: { createdAt: '2026-12-01..2026-12-02' } },
    { id: 'chatted', label: 'Chats started', hint: '', value: 3, before: 0, section: null, filters: {} },
  ],
  daily: [{ date: '2026-12-01', opened: 3, resolved: 1 }, { date: '2026-12-02', opened: 4, resolved: 2 }],
  quality: {
    onTime: 75, due: 4, replied: 4, firstReplyMinutes: 45, solvingMinutes: 210, rated: 2, satisfied: 50,
    parts: { status: [{ key: 'open', count: 4 }], priority: [{ key: 'high', count: 3 }], category: [{ key: '', count: 7 }], channel: [{ key: 'email', count: 7 }] },
  },
  before: empty,
  agents: [{ agent: 'agent@acme.com', resolved: 3, rated: 2, rating: 4.5, solvingMinutes: 4320 }, { agent: 'new@acme.com', resolved: 1, rated: 0, rating: null, solvingMinutes: null }],
};
const GET = `GET ${API}/dashboard`;
const render = () => renderPage(<Dashboard title="Dashboard" />, { session: agent, definition });

afterEach(() => vi.unstubAllGlobals());

describe('The dashboard', () => {
  it('writes times and comparisons in words', () => {
    expect([long(null), long(12.4), long(90), long(4320)]).toEqual(['—', '12.4 min', '1.5 h', '3 days']);
    expect(compared('3', 1)).toBe('3 in the day before');
    expect(compared('3', 7)).toBe('3 in the 7 days before');
  });

  it('shows the numbers, and a number leads to its list', async () => {
    const api = mockApi({ [GET]: board });
    render();
    const now = await screen.findByRole('list', { name: 'Right now' });
    expect(within(now).getByRole('link', { name: /Open tickets/ })).toHaveAttribute('href', expect.stringContaining('/tickets?f.status=open%2Cwaiting-on-customer'));
    const period = screen.getByRole('list', { name: 'In this period' });
    expect(within(period).getByRole('link', { name: /Tickets opened/ })).toHaveTextContent('75 in the 2 days before');
    expect(within(period).queryByRole('link', { name: /Chats started/ })).not.toBeInTheDocument();
    expect(period).toHaveTextContent('First reply on time75%None in the 2 days before');
    expect(period).toHaveTextContent('4 or 5 stars, of 2 ratings');
    expect(screen.getByRole('table', { name: 'Who resolved the most' })).toHaveTextContent('agent@acme.com34.5 of 5 (2)3 days');
    expect(screen.getByRole('table', { name: 'Who resolved the most' })).toHaveTextContent('new@acme.com1——');
    expect(screen.getByText(/Not set is the largest part/)).toBeInTheDocument();
    const { query } = api.to(GET)[0]!;
    expect(query.get('to')).toBe(dates.todayKey());
    expect(query.get('from')).toBe(dates.addDays(dates.todayKey(), -29));
  });

  it('asks for other days', async () => {
    const api = mockApi({ [GET]: { ...board, quality: { ...board.quality, ...empty }, before: { ...empty, due: 2, onTime: 50, rated: 1, satisfied: 100 }, agents: [] } });
    render();
    const period = await screen.findByRole('list', { name: 'In this period' });
    expect(period).toHaveTextContent('First reply on time—50% in the 2 days before');
    expect(period).toHaveTextContent('100% in the 2 days before');
    expect(screen.getByText('No ticket with an assignee was resolved in this period.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '7 days' }));
    await waitFor(() => expect(api.to(GET).at(-1)!.query.get('from')).toBe(dates.addDays(dates.todayKey(), -6)));
  });

  it('follows the records, and can be tried again', async () => {
    const send = stubEvents();
    const api = mockApi({ [GET]: () => { throw new Error('down'); } });
    render();
    await userEvent.click(await screen.findByRole('button', { name: /try again|retry/i }));
    await waitFor(() => expect(api.to(GET).length).toBeGreaterThan(1));
    api.set(GET, board);
    send('record', { module: 'tickets', id: 't1', action: 'created' });
    expect(await screen.findByRole('list', { name: 'Right now' })).toBeInTheDocument();
  });
});

describe('A list opened from a number', () => {
  const columns = ['status', 'createdAt', 'dueBy', 'active', 'rating'].map((field) => ({ field, header: field }));
  it('reads its filters from the address', () => {
    const read = (text: string) => linkedFilters(new URLSearchParams(text), columns);
    expect(read('f.status=open,closed&f.createdAt=2026-12-01..2026-12-02&f.other=x')).toEqual([
      { field: 'status', op: 'in', values: ['open', 'closed'] }, { field: 'createdAt', op: 'between', values: ['2026-12-01', '2026-12-02'] },
    ]);
    expect(read('f.dueBy=..2026-12-02&f.createdAt=2026-12-01..')).toEqual([{ field: 'createdAt', op: 'gte', value: '2026-12-01' }, { field: 'dueBy', op: 'lte', value: '2026-12-02' }]);
    expect(read('f.active=true')).toEqual([{ field: 'active', op: 'is_true' }]);
    expect(read('f.active=false')).toEqual([{ field: 'active', op: 'is_false' }]);
  });

  it('asks for exactly those rows', async () => {
    const api = mockApi({ [T('tickets')]: rows([]) });
    renderPage(<Tickets title="Tickets" />, { session: agent, definition, path: '/?f.status=open&f.priority=high,urgent' });
    await waitFor(() => expect(lastQuery(api, 'tickets')?.filters).toEqual(expect.arrayContaining([
      { field: 'status', op: 'eq', value: 'open' }, { field: 'priority', op: 'in', values: ['high', 'urgent'] },
    ])));
    expect(screen.getByRole('combobox', { name: 'Status' })).toHaveTextContent('Open');
  });
});
