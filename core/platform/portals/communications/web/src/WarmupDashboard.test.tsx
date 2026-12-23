import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition, forbidden, member } from './fixtures.ts';
import { toneOf, WarmupDashboard } from './WarmupDashboard.tsx';
import { dashboard, domain, W } from './warmupFixtures.ts';

const PATH = `GET ${W}/dashboard`;
const open = (answer: unknown = dashboard()) => {
  const api = mockApi({ [PATH]: answer });
  renderPage(<WarmupDashboard />, { definition, session: member });
  return api;
};

describe('warm-up dashboard', () => {
  it('shows the tiles, the statuses, where mail landed, the chart and the domains', async () => {
    open(dashboard({ domains: [domain('acme.com'), domain('bad.com', { score: 40 }), domain('ok.com', { score: 75 }), domain('new.com', { score: null, checkedAt: null })] }));
    expect(await screen.findByText('Average health')).toBeInTheDocument();
    expect(screen.getByText('94%')).toBeInTheDocument();
    expect(screen.getByText('2 / 3')).toBeInTheDocument();
    expect(screen.getByText('120')).toBeInTheDocument();
    expect(screen.getByText('3 failed · 2 skipped')).toBeInTheDocument();
    expect(screen.getByText('Warming up: 1')).toBeInTheDocument();
    expect(screen.getByText('Needs recovery: 0')).toBeInTheDocument();
    const landed = screen.getByRole('list', { name: 'Where mail landed' });
    expect(within(landed).getByText('In spam')).toBeInTheDocument();
    expect(within(landed).getByText('Never arrived')).toBeInTheDocument();
    expect(screen.getByText('2026-12-23: 25 sent, 6 answers, 2 in spam')).toBeInTheDocument();
    expect(screen.getByText('90 / 100')).toBeInTheDocument();
    expect(screen.getByText('40 / 100')).toBeInTheDocument();
    expect(screen.getByText('75 / 100')).toBeInTheDocument();
    expect(screen.getByText('Not checked yet')).toBeInTheDocument();
    expect(screen.queryByText(/No mailbox is in the pool yet/)).not.toBeInTheDocument();
  });

  it('says what to do first when the pool is empty', async () => {
    open(dashboard({
      mailboxes: { total: 0, most: 100, enabled: 0, averageHealth: null, byStatus: { warming: 0, ready: 0, 'needs-recovery': 0, paused: 0, error: 0 } }, domains: [], chart: [],
    }));
    expect(await screen.findByText(/No mailbox is in the pool yet/)).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
    expect(screen.getByText(/The domains of the mailboxes show here/)).toBeInTheDocument();
  });

  it('asks for another range', async () => {
    const api = open();
    await screen.findByText('Average health');
    await userEvent.click(screen.getByRole('button', { name: '30 days' }));
    await waitFor(() => expect(api.to(PATH).some((c) => c.query.get('days') === '30')).toBe(true));
  });

  it('says when it does not load, and tries again', async () => {
    const api = open(forbidden);
    expect(await screen.findByText(forbidden.body.error)).toBeInTheDocument();
    api.set(PATH, dashboard());
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Average health')).toBeInTheDocument();
  });

  it('judges a percentage', () => {
    expect([null, 95, 80, 10].map(toneOf)).toEqual(['neutral', 'good', 'warn', 'bad']);
  });
});
