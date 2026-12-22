import { dates } from '@dashapp/platform-ui';
import { checkForm, mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Insights } from './api.ts';
import { agent, API, M, page, settings } from './fixtures.ts';
import { LearningInsights } from './LearningInsights.tsx';
import { windowSchema } from './schemas.ts';

const zero = { views: 0, plays: 0, likes: 0, comments: 0, saves: 0, shares: 0, downloads: 0, helpful: 0, notHelpful: 0, linkClicks: 0 };
const insights: Insights = {
  ...zero, views: 12, plays: 9, likes: 3, helpful: 3, notHelpful: 1,
  from: '2026-12-01', to: '2026-12-02', published: 1, total: 2, uniqueViewers: 4, completedViews: 6, completionRate: 50, helpfulRate: 75,
  daily: [{ ...zero, date: '2026-12-01', views: 5 }, { ...zero, date: '2026-12-02', views: 7 }],
  top: [{ ...zero, id: 'l1', title: 'Getting started', status: 'published', views: 12, plays: 9 }],
  byTopic: [{ key: 'tp1', label: 'Basics', views: 12, plays: 9 }],
  byLanguage: [{ key: 'en', label: 'English', views: 12, plays: 9 }],
};
const render = () => renderPage(<LearningInsights title="Insights" />, { session: agent });

describe('Learning insights', () => {
  it('checks the window like the server', () => {
    const wrong = (from: string, to: string) => checkForm(windowSchema, { from, to }).errors;
    expect(wrong('', '2026-12-01').from).toBe('Pick the first and last day');
    expect(wrong('2026-12-02', '2026-12-01').to).toBe('The window ends before it starts.');
    expect(wrong('2025-01-01', '2026-12-01').to).toBe('Pick at most 366 days.');
    expect(wrong('2026-01-01', '2026-12-31')).toEqual({});
  });

  it('shows the figures for the last 30 days', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: settings, [`GET ${M('learnings')}`]: page([]), [`GET ${API}/insights`]: insights });
    render();
    expect(await screen.findByText('Getting started')).toBeInTheDocument();
    expect(screen.getByText('50%')).toBeInTheDocument();
    expect(screen.getByText('1 of 2')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'By topic' })).toHaveTextContent('Basics');
    const call = api.to(`GET ${API}/insights`)[0];
    expect(call?.query.get('from')).toBeTruthy();
    expect(call?.query.has('learning')).toBe(false);
  });

  it('keeps a wrong window from loading', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: settings, [`GET ${M('learnings')}`]: page([]), [`GET ${API}/insights`]: insights });
    render();
    await screen.findByText('Getting started');
    const from = screen.getByLabelText('From');
    await userEvent.clear(from);
    await userEvent.type(from, '2099-01-01');
    await userEvent.click(screen.getByRole('button', { name: 'Show' }));
    expect(await screen.findByText('The window ends before it starts.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/insights`)).toHaveLength(1);
  });

  it('says when insights are switched off', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: { ...settings, learning: { ...settings.learning, insights: false } }, [`GET ${M('learnings')}`]: page([]) });
    render();
    expect(await screen.findByText('Insights are switched off on the Settings page.')).toBeInTheDocument();
    expect(api.to(`GET ${API}/insights`).length).toBeLessThanOrEqual(1);
  });

  it('loads a new window for one learning', async () => {
    const quiet: Insights = { ...insights, top: [], byTopic: [], byLanguage: [] };
    const api = mockApi({
      [`GET ${API}/settings`]: settings,
      [`GET ${M('learnings')}`]: page([record({ title: 'Getting started' }, { id: 'l1' })]),
      [`GET ${API}/insights`]: quiet,
    });
    render();
    expect(await screen.findByText('No views in this window.')).toBeInTheDocument();
    expect(screen.getAllByText('Nothing yet.')).toHaveLength(2);
    await userEvent.click(screen.getByLabelText('Learning'));
    await userEvent.click(await screen.findByRole('option', { name: 'Getting started' }));
    await vi.waitFor(() => expect(api.to(`GET ${API}/insights`).at(-1)?.query.get('learning')).toBe('l1'));
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-11-01' } });
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-11-30' } });
    await userEvent.click(screen.getByRole('button', { name: 'Show' }));
    await vi.waitFor(() => expect(api.to(`GET ${API}/insights`).at(-1)?.query.get('to')).toBe('2026-11-30'));
    const last = api.to(`GET ${API}/insights`).at(-1);
    expect([last?.query.get('from'), last?.query.get('learning')]).toEqual(['2026-11-01', 'l1']);
  });

  it('jumps to the last week, and shows another figure by day', async () => {
    const api = mockApi({ [`GET ${API}/settings`]: settings, [`GET ${M('learnings')}`]: page([]), [`GET ${API}/insights`]: insights });
    render();
    await screen.findByText('Getting started');
    const last = within(screen.getByRole('group', { name: 'Last days' }));
    expect(last.getByRole('button', { name: '30 days' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(last.getByRole('button', { name: '7 days' }));
    expect(last.getByRole('button', { name: '7 days' })).toHaveAttribute('aria-pressed', 'true');
    const today = dates.todayKey();
    await waitFor(() => expect(api.to(`GET ${API}/insights`).at(-1)?.query.get('from')).toBe(dates.addDays(today, -6)));
    expect(api.to(`GET ${API}/insights`).at(-1)?.query.get('to')).toBe(today);
    expect(await screen.findByLabelText('Views per day from 2026-12-01 to 2026-12-02')).toBeInTheDocument();
    await userEvent.click(screen.getByLabelText('Show'));
    await userEvent.click(await screen.findByRole('option', { name: 'Likes' }));
    expect(await screen.findByLabelText('Likes per day from 2026-12-01 to 2026-12-02')).toBeInTheDocument();
  });

  it('shows when the figures cannot be loaded', async () => {
    mockApi({ [`GET ${API}/settings`]: settings, [`GET ${M('learnings')}`]: page([]), [`GET ${API}/insights`]: { status: 500, body: { error: 'Insights are down' } } });
    render();
    expect(await screen.findByText('Insights are down')).toBeInTheDocument();
  });
});
