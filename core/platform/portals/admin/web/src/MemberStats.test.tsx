import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ADMIN, owner } from './fixtures.ts';
import { compared, MemberTrends, share } from './MemberStats.tsx';

vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null, Doughnut: () => null }));

const PATH = `GET ${ADMIN}/member-stats`;
const stats = {
  from: '2026-12-18', to: '2026-12-19', days: ['2026-12-18', '2026-12-19'], members: 4, undated: 1, joined: 2, left: 1, active: 3, activeToday: 2,
  previous: { joined: 1, left: 2, active: 3 },
  trend: { joined: [0, 2], left: [1, 0], active: [1, 3] },
  cities: [{ label: 'Pune', count: 2 }],
  map: [{ label: 'Pune', count: 2, lat: 18.5, lon: 73.9 }, { label: 'Goa', count: 1, lat: null, lon: null }],
  targets: { members: 10, active: 75 },
};
const page = () => renderPage(<MemberTrends />, { session: owner });

describe('Who comes and goes', () => {
  it('compares with the period before', () => {
    expect(compared(3, 3, 7)).toBe('The same as in the 7 days before');
    expect(compared(5, 3, 7)).toBe('2 more than in the 7 days before');
    expect(compared(1, 3, 7)).toBe('2 fewer than in the 7 days before');
    expect(share({ active: 1, members: 3 })).toBe(33);
    expect(share({ active: 5, members: 3 })).toBe(100);
    expect(share({ active: 0, members: 0 })).toBe(0);
  });

  it('shows the figures with targets and cities, for another period too', async () => {
    const api = mockApi({ [PATH]: stats });
    page();
    expect(await screen.findByText('3 (75%)')).toBeInTheDocument();
    expect(screen.getByText('1 more than in the 30 days before')).toBeInTheDocument();
    expect(screen.getByText('4 of 10: 6 to go')).toBeInTheDocument();
    expect(screen.getByText('75% of 75%: reached')).toBeInTheDocument();
    expect(screen.getByText(/^1 of 4 members have no/)).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Cities: Pune' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /dots on a map of the world/ })).toBeInTheDocument();
    expect(screen.getByText('Pune: 2 members')).toBeInTheDocument();
    expect(screen.getByText('Not on the map: Goa (1).')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'App settings' })).toHaveAttribute('href', '/o/acme/app-settings');
    await userEvent.click(screen.getByRole('combobox', { name: 'Period' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Last 90 days' }));
    expect(await screen.findByText('1 more than in the 90 days before')).toBeInTheDocument();
    expect(api.to(PATH).map((c) => c.query.get('days'))).toEqual(['30', '90']);
  });

  it('says when there are no targets or cities, and when the figures fail', async () => {
    const api = mockApi({ [PATH]: { ...stats, undated: 0, cities: [], map: [], targets: { members: null, active: null } } });
    const { unmount } = page();
    expect(await screen.findByText(/^No targets yet/)).toBeInTheDocument();
    expect(screen.getByText('Nobody gave a city yet.')).toBeInTheDocument();
    expect(screen.queryByText(/no "Joined on" date/)).not.toBeInTheDocument();
    unmount();
    api.set(PATH, { status: 500, body: { error: 'Figures are down' } });
    page();
    expect(await screen.findByText('Figures are down')).toBeInTheDocument();
  });
});
