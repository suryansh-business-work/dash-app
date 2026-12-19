import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Alerts, statusOf } from './Alerts.tsx';
import { API, M, emptyPage, member, show } from './fixtures.ts';

const big = record({ name: 'Big day', tile: 'revenue-collected', condition: 'above', threshold: 500, days: '7', recipients: ['asha@acme.com'], active: true }, { id: 'a1' });
const paused = record({ name: 'Quiet', tile: 'costs-total', condition: 'rises-by', threshold: 20, days: '30', active: false }, { id: 'a2' });

describe('statusOf', () => {
  it('names each state', () => {
    expect(statusOf(undefined, true).label).toBe('Not checked yet');
    expect(statusOf({ checkedAt: null, notifiedAt: null, status: 'triggered', value: 1, change: null, error: null }, true)).toEqual({ label: 'Tripped', tone: 'bad' });
    expect(statusOf({ checkedAt: null, notifiedAt: null, status: 'ok', value: 1, change: null, error: null }, false).label).toBe('Paused');
    expect(statusOf({ checkedAt: null, notifiedAt: null, status: 'ok', value: 1, change: null, error: null }, true)).toEqual({ label: 'OK', tone: 'good' });
  });
});

describe('Alerts', () => {
  it('lists alerts with what they watch and their state, and checks one by hand', async () => {
    const api = mockApi({
      [`GET ${M}/alerts`]: { ...emptyPage, items: [big, paused], total: 2 },
      [`GET ${API}/alerts/state`]: { a1: { checkedAt: null, notifiedAt: null, status: 'error', value: null, change: null, error: 'no-comparison' } },
      [`POST ${API}/alerts/a1/check`]: { status: 'triggered', value: 1000, change: null, error: null, notified: true },
    });
    show(<Alerts title="Alerts" />);
    expect((await screen.findAllByText(/Revenue: collected is above 500/)).length).toBeGreaterThan(0);
    expect(screen.getByText('Cannot check')).toBeInTheDocument();
    expect(screen.getByText('There is no earlier figure to compare with.')).toBeInTheDocument();
    expect(screen.getByText('Paused')).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Check now' })[0]!);
    expect(await screen.findByText('Big day tripped and its recipients were told.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/alerts/state`).length).toBeGreaterThan(1);
  });

  it('leads from an alert on a figure of our own to its dashboard', async () => {
    const own = record({ name: 'Won', tile: 'dashboard-figure', figure: 'd1/won', condition: 'below', threshold: 5, active: true }, { id: 'a5' });
    mockApi({ [`GET ${M}/alerts`]: { ...emptyPage, items: [own], total: 1 }, [`GET ${API}/alerts/state`]: {} });
    show(<Alerts title="Alerts" />);
    expect(await screen.findByRole('link', { name: 'Open its dashboard' })).toHaveAttribute('href', '/o/acme/dashboards?id=d1');
  });

  it('lets only owners and admins check by hand', async () => {
    mockApi({ [`GET ${M}/alerts`]: { ...emptyPage, items: [big], total: 1 }, [`GET ${API}/alerts/state`]: {} });
    show(<Alerts title="Alerts" />, member);
    expect(await screen.findByText('Not checked yet')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Check now' })).not.toBeInTheDocument();
  });

  it('says when there are none', async () => {
    mockApi({ [`GET ${M}/alerts`]: emptyPage, [`GET ${API}/alerts/state`]: {} });
    show(<Alerts title="Alerts" />);
    expect(await screen.findByText('No alerts yet. Add one below.')).toBeInTheDocument();
  });

  it('fills in what an alert leaves out, and says how each check went', async () => {
    const bare = record({}, { id: 'a3' });
    const odd = record({ name: 'Odd', tile: 'gone-tile', condition: 'sideways', threshold: 1, days: '30' }, { id: 'a4' });
    const answers: unknown[] = [
      { status: 'ok', value: 1, change: null, error: null, notified: false },
      { status: 'error', value: null, change: null, error: 'tile-gone', notified: false },
      { status: 'error', value: null, change: null, error: 'something-new', notified: false },
      { status: 500, body: { error: 'The checker is down' } },
      { status: 'error', value: null, change: null, error: null, notified: false },
      { status: 'triggered', value: 9, change: null, error: null, notified: false },
    ];
    const api = mockApi({
      [`GET ${M}/alerts`]: { ...emptyPage, items: [bare, odd], total: 2 },
      [`GET ${API}/alerts/state`]: { a3: { checkedAt: null, notifiedAt: null, status: 'error', value: null, change: null, error: 'odd-thing' } },
      [`POST ${API}/alerts/a3/check`]: () => answers.shift(),
    });
    show(<Alerts title="Alerts" />);
    expect(await screen.findByText('odd-thing')).toBeInTheDocument();
    expect(screen.getByText(/gone-tile\s+1/)).toBeInTheDocument();
    expect(screen.getByText('over the last 7 days')).toBeInTheDocument();
    expect(screen.getByText('over the last 30 days')).toBeInTheDocument();
    const check = screen.getAllByRole('button', { name: 'Check now' })[0]!;
    for (const text of [
      'The alert is under its line.',
      'That figure is no longer on its dashboard.',
      'The alert could not be checked.',
      'The checker is down',
    ]) {
      await userEvent.click(check);
      expect(await screen.findByText(text)).toBeInTheDocument();
    }
    await userEvent.click(check);
    expect(await screen.findByText('The alert could not be checked.')).toBeInTheDocument();
    await userEvent.click(check);
    expect(await screen.findByText('The alert tripped.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/alerts/a3/check`)).toHaveLength(6);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('The alert tripped.')).not.toBeInTheDocument();
  });
});
