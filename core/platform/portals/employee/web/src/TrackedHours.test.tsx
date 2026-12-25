import { dates, formatDate, formatMoney } from '@dashapp/platform-ui';
import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { Minutes, TrackedMonth } from './desk.ts';
import { definition, ME, member } from './fixtures.ts';
import { hoursText, TrackedHours } from './TrackedHours.tsx';

const G = `GET ${ME}/tracked`;
const minutes = (workedMinutes: number, targetMinutes: number): Minutes => ({ workedMinutes, targetMinutes, activeMinutes: 300, offComputerMinutes: 45, idleMinutes: 5 });
const month = (over: Partial<TrackedMonth> = {}): TrackedMonth => ({
  month: '2026-06', today: '2026-06-12', total: minutes(450, 960), details: 'https://tracker.test/o/acme/my-time', days: [{ day: '2026-06-12', ...minutes(450, 480) }], ...over,
});
const page = (at = '/o/acme/tracked-hours?month=2026-06') => renderPage(<TrackedHours title="Tracked hours" />, { definition, session: member, path: at });

describe('Tracked hours', () => {
  it('writes minutes as hours', () => {
    expect([0, 45, 60, 450.4].map(hoursText)).toEqual(['0 min', '45 min', '1 h', '7 h 30 min']);
  });

  it('shows a month against what was expected', async () => {
    const api = mockApi({ [G]: month({ earned: { rate: 300, currency: 'INR', amount: 2250 } }) });
    page();
    const table = within(await screen.findByRole('table', { name: 'Tracked days' }));
    expect(table.getByText(formatDate('2026-06-12'))).toBeInTheDocument();
    expect(table.getByText('7 h 30 min')).toBeInTheDocument();
    expect(screen.getByText(formatMoney(2250, 'INR'))).toBeInTheDocument();
    expect(screen.getByText(`${formatMoney(300, 'INR')} an hour`)).toBeInTheDocument();
    expect(screen.getByText('8 h 30 min less than expected')).toBeInTheDocument();
    expect(screen.getByText('Today still counts, and changes as you work.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the Time Tracker' })).toHaveAttribute('href', 'https://tracker.test/o/acme/my-time');
    expect(api.to(G)[0]!.query.get('month')).toBe('2026-06');
    api.set(G, month({ month: '2026-05', days: [], total: minutes(0, 0), details: null }));
    fireEvent.change(screen.getByLabelText('Month'), { target: { value: '2026-05' } });
    expect(await screen.findByText('Nothing was tracked this month.')).toBeInTheDocument();
    expect(screen.queryByText('Earned')).not.toBeInTheDocument();
    expect(screen.queryByText(/expected$/)).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open the Time Tracker' })).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Month'), { target: { value: '' } });
    await waitFor(() => expect(api.to(G).at(-1)!.query.get('month')).toBe(dates.monthOf(dates.todayKey())));
  });

  it('says when the hours are full, and reads a wrong month as this one', async () => {
    const api = mockApi({ [G]: month({ total: minutes(500, 480) }) });
    page('/o/acme/tracked-hours?month=soon');
    expect(await screen.findByText('As expected or more')).toBeInTheDocument();
    expect(api.to(G)[0]!.query.get('month')).toBe(dates.monthOf(dates.todayKey()));
  });
});
