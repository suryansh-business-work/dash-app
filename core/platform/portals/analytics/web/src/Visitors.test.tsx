import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Dimension, Group, TrafficAnswer } from './api.ts';
import { API, show, tile, window2 } from './fixtures.ts';
import { Visitors } from './Visitors.tsx';

// Chart.js cannot update a chart on jsdom's canvas, which has no size and draws nothing.
vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null, PolarArea: () => null }));

const group = (key: string, sessions: number): Group => ({ key, visitors: sessions - 1, sessions, share: 50, bounceRate: 25, avgTimeMs: 60_000, goals: 1, goalRate: 10, value: 499 });
const DIMENSIONS: Dimension[] = ['channel', 'source', 'medium', 'campaign', 'term', 'content', 'referrer', 'landing', 'country', 'language', 'browser', 'os', 'device'];
const groups = { ...Object.fromEntries(DIMENSIONS.map((d) => [d, []])), channel: [group('search', 6), group('', 4)], country: [group('IN', 10)] } as unknown as TrafficAnswer['groups'];
const answer: TrafficAnswer = {
  window: window2,
  tiles: [tile('traffic-visitors', 'Visitors', 8, 4), tile('traffic-sessions', 'Visits', 10, 5)],
  series: { buckets: window2.buckets, counts: [4, 6], people: [3, 5] } as TrafficAnswer['series'],
  groups,
  goalEvents: ['sign_up'],
  truncated: false,
};
const none = { ...answer, tiles: [tile('traffic-visitors', 'Visitors', 0, 0)] };

describe('Visitors', () => {
  it('narrows to the visits of a chosen row, and back', async () => {
    const api = mockApi({ [`GET ${API}/traffic`]: answer });
    show(<Visitors title="Visitors" />);
    const table = await screen.findByRole('table', { name: 'Visitors by channel' });
    expect(within(table).getByText('Organic search')).toBeInTheDocument();
    expect(screen.getByText('sign_up')).toBeInTheDocument();
    expect(api.calls[0]?.query.get('credit')).toBe('last');
    await userEvent.click(within(table).getByText('Not known'));
    const chips = await screen.findByRole('group', { name: 'Only these visits' });
    expect(within(chips).getByText('Channel: Not known')).toBeInTheDocument();
    await waitFor(() => expect(api.calls.at(-1)?.query.get('channel')).toBe('(none)'));
    await userEvent.click(within(await screen.findByRole('table', { name: 'Visitors by channel' })).getByText('Organic search'));
    await waitFor(() => expect(api.calls.at(-1)?.query.get('channel')).toBe('search'));
    await userEvent.click(screen.getByTestId('CancelIcon'));
    await waitFor(() => expect(api.calls.at(-1)?.query.has('channel')).toBe(false));
    expect(screen.queryByRole('group', { name: 'Only these visits' })).not.toBeInTheDocument();
  });

  it('groups by another thing and credits the first visit', async () => {
    const api = mockApi({ [`GET ${API}/traffic`]: answer });
    show(<Visitors title="Visitors" />);
    await userEvent.click(await screen.findByRole('tab', { name: 'Places' }));
    expect(within(screen.getByRole('table', { name: 'Visitors by country' })).getByText('India')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Group by' }));
    await userEvent.click(screen.getByRole('option', { name: 'Language' }));
    expect(screen.getByRole('table', { name: 'Visitors by language' })).toBeInTheDocument();
    expect(screen.getByText('No visits in this period.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'First page' }));
    expect(screen.queryByRole('combobox', { name: 'Group by' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Credit goals to' }));
    await userEvent.click(screen.getByRole('option', { name: 'The person’s first visit ever' }));
    await waitFor(() => expect(api.calls.at(-1)?.query.get('credit')).toBe('first'));
  });

  it('puts the countries on a map, and names those it cannot place', async () => {
    const countries = [group('IN', 10), group('US', 4), group('ZZ', 3), group('XX', 0)];
    mockApi({ [`GET ${API}/traffic`]: { ...answer, groups: { ...groups, country: countries } } });
    show(<Visitors title="Visitors" />);
    await userEvent.click(await screen.findByRole('tab', { name: 'Places' }));
    const map = await screen.findByRole('img', { name: /Where visitors are, as dots on a map/ });
    expect(within(map).getByText('India: 9 visitors')).toBeInTheDocument();
    expect(within(map).getByText('United States: 3 visitors')).toBeInTheDocument();
    expect(within(map).getAllByText(/visitors$/)).toHaveLength(2);
    expect(screen.getByText(/Not on the map: Unknown Region \(2\)\./)).toBeInTheDocument();
    expect(screen.getByText(/no city is known/)).toBeInTheDocument();
    // Only a grouping by country has a map.
    await userEvent.click(screen.getByRole('combobox', { name: 'Group by' }));
    await userEvent.click(screen.getByRole('option', { name: 'Language' }));
    expect(screen.queryByRole('img', { name: /on a map/ })).not.toBeInTheDocument();
  });

  it('leads to the tracking setup when nothing was ever counted', async () => {
    mockApi({ [`GET ${API}/traffic`]: none });
    show(<Visitors title="Visitors" />);
    expect(await screen.findByText(/No visits yet/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Tracking setup' })).toHaveAttribute('href', expect.stringContaining('tracking'));
  });

  it('says when the visits could not be read', async () => {
    mockApi({ [`GET ${API}/traffic`]: { status: 500, body: { error: 'The store is away' } } });
    show(<Visitors title="Visitors" />);
    expect(await screen.findByText('The store is away')).toBeInTheDocument();
  });
});
