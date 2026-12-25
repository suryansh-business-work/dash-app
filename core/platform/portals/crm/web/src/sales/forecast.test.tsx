import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../fixtures.ts';
import type { Forecast, ScoredDeal } from './api.ts';
import { ForecastPage } from './ForecastPage.tsx';

vi.mock('react-chartjs-2', () => ({ Bar: () => <canvas />, Line: () => <canvas /> }));
vi.setConfig({ testTimeout: 30_000 });
afterEach(() => vi.unstubAllGlobals());

const AT = `GET ${CRM}/sales/forecast`;
const deal = (id: string, more: Partial<ScoredDeal> = {}): ScoredDeal => ({
  id, name: `Deal ${id}`, company: 'Blue Ltd', owner: 'Sam', stage: 'Proposal', value: 1000, chance: 40, weighted: 400, expectedClose: '2026-12-31', inStage: 3, score: 70,
  reasons: [{ points: 15, of: 15, text: '3 days in this stage' }], ...more,
});
const full: Forecast = {
  totals: { open: 3, value: 3000, weighted: 1200, won: 500, lost: 1 },
  months: [{ month: '', value: 1000, weighted: 400, deals: 1 }, { month: '2026-12', value: 2000, weighted: 800, deals: 2 }],
  owners: [{ owner: 'Sam', won: 500, deals: 1, open: 3000 }],
  hints: [{ tone: 'warn', text: '1 deal has not moved for 30 days', value: 1000, deals: ['b'] }, { tone: 'good', text: 'Referral converts 3 times better', value: null, deals: [] }],
  deals: [deal('a'), deal('b', { score: 40, expectedClose: '' }), deal('c', { score: 10 })],
};
const show = (answer: unknown) => {
  const api = mockApi({ [AT]: answer });
  renderPage(<ForecastPage title="Deal forecast" />, { session: member, definition });
  return api;
};
const rows = () => within(screen.getByRole('list', { name: 'Open deals' })).getAllByRole('link').map((a) => a.textContent);

describe('the deal forecast', () => {
  it('shows the money, what stands out, and why a deal has its score', async () => {
    show(full);
    expect(await screen.findByText('Expected income')).toBeInTheDocument();
    expect(rows()).toEqual(['Deal a', 'Deal b', 'Deal c']);
    expect(screen.getByRole('link', { name: 'Deal a' })).toHaveAttribute('href', '/o/acme/deals/a');
    expect(screen.getByText('Score 10')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Show them' }));
    expect(rows()).toEqual(['Deal b']);
    await userEvent.click(screen.getByRole('button', { name: 'Show all deals' }));
    expect(rows()).toHaveLength(3);
    await userEvent.click(screen.getByRole('button', { name: 'Why 70 for Deal a' }));
    expect(screen.getByRole('list', { name: 'Reasons for Deal a' })).toHaveTextContent('3 days in this stage (15 of 15)');
    expect(screen.getByRole('list', { name: 'Owners' })).toHaveTextContent('won in 1 deals');
  });

  it('says so without deals, and when it cannot be loaded', async () => {
    const api = show({ totals: { open: 0, value: 0, weighted: 0, won: 0, lost: 0 }, months: [], owners: [], hints: [], deals: [] });
    expect(await screen.findByText('No open deals.')).toBeInTheDocument();
    api.set(AT, { status: 500, body: { error: 'Broken.' } });
    renderPage(<ForecastPage title="Deal forecast" />, { session: member, definition });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
  });
});
