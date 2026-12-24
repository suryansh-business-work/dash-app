import { dates } from '@dashapp/platform-ui';
import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, bot, ends, graph, renderAt, report } from './fixtures.tsx';
import { lasted, Report } from './Report.tsx';

const REPORT = `GET ${API}/report`;
const today = dates.todayKey();
const open = (answer: unknown = report()) => {
  const api = mockApi({ [REPORT]: answer, [`GET ${API}/bots`]: { items: [bot()] } });
  renderAt(<Report title="Analytics" />);
  return api;
};

describe('analytics', () => {
  it('says how long something took', () => {
    expect([null, 45, 200, 7500].map(lasted)).toEqual(['—', '45 s', '3 min', '2 h 5 min']);
  });

  it('shows how conversations ended, per day and per bot', async () => {
    open();
    expect(await screen.findByText('77.8%', { selector: 'p' })).toBeInTheDocument();
    expect(screen.getByText('5 finished, 2 given to a person')).toBeInTheDocument();
    expect(screen.getByText('1.8 s for an answer')).toBeInTheDocument();
    const days = within(screen.getByRole('list', { name: 'Conversations per day' })).getAllByRole('listitem');
    expect(days.map((d) => d.textContent)).toEqual(['2026-12-09: 0 started', '2026-12-10: 10 started (5 finished, 2 given to a person, 1 abandoned, 1 failed, 1 going on)']);
    const row = within(screen.getByRole('table', { name: 'Bots' })).getAllByRole('row')[1]!;
    expect(within(row).getAllByRole('cell').map((c) => c.textContent)).toEqual(['Front desk', '8', '10', '5', '2', '1', '1', '77.8%', '3 min']);
  });

  it('opens one bot with how many people reached each step', async () => {
    const api = open();
    const name = await screen.findByRole('button', { name: 'Front desk' });
    api.set(REPORT, report({ steps: [{ node: graph.nodes[0]!, people: 8, runs: 10, left: 0 }, { node: graph.nodes[1]!, people: 6, runs: 7, left: 3 }] }));
    await userEvent.click(name);
    const table = within(await screen.findByRole('table', { name: 'Steps' }));
    expect(table.getAllByRole('row').slice(1).map((r) => within(r).getAllByRole('cell').map((c) => c.textContent))).toEqual([
      ['StartA message starts the bot', '8', '100%', '0'], ['ButtonsHow can we help?', '6', '75%', '3'],
    ]);
    expect(screen.getByRole('combobox', { name: 'Bot' })).toHaveTextContent('Front desk');
    expect(api.to(REPORT).at(-1)!.query.toString()).toContain('bot=b1');
  });

  it('reads other days', async () => {
    const api = open();
    await screen.findByRole('table', { name: 'Bots' });
    expect(api.to(REPORT)[0]!.query.toString()).toContain(`from=${dates.addDays(today, -29)}&to=${today}&offset=`);
    await userEvent.click(screen.getByRole('button', { name: '7 days' }));
    await waitFor(() => expect(api.to(REPORT).at(-1)!.query.toString()).toContain(`from=${dates.addDays(today, -6)}`));
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-01-02' } });
    await waitFor(() => expect(api.to(REPORT).at(-1)!.query.toString()).toContain('from=2026-01-02'));
    const asked = api.to(REPORT).length;
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '' } });
    expect(api.to(REPORT)).toHaveLength(asked);
    await userEvent.click(screen.getByRole('combobox', { name: 'Bot' }));
    await userEvent.click(screen.getByRole('option', { name: 'Front desk' }));
    await waitFor(() => expect(api.to(REPORT).at(-1)!.query.toString()).toContain('bot=b1'));
  });

  it('says when there is nothing, and when it cannot be read', async () => {
    const api = open({ status: 400, body: { error: 'Choose at most 366 days, the first one before the last.' } });
    expect(await screen.findByText(/Choose at most 366 days/)).toBeInTheDocument();
    const none = ends({ started: 0, rate: null, avgSeconds: null, avgSteps: null });
    api.set(REPORT, report({ totals: { ...none, people: 0, chats: 0 }, ai: { calls: 0, failed: 0, avgMs: null, tokens: 0 } }));
    await userEvent.click(screen.getByRole('button', { name: '30 days' }));
    await userEvent.click(screen.getByRole('button', { name: /try again|retry/i }));
    expect(await screen.findByText('No bot talked with anybody in these days.')).toBeInTheDocument();
  });
});
