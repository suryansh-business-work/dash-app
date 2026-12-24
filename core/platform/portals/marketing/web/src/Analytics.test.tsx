import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { Analytics } from './Analytics.tsx';
import type { Analytics as Data } from './api.ts';
import { API, definition, member } from './fixtures.ts';

const funnelOf = (over: object = {}) => ({
  contacts: 20, lost: 4, leadType: '', origin: '',
  steps: [{ stage: 'new', reached: 20, conversion: 100 }, { stage: 'converted', reached: 5, conversion: 25 }], timeInStage: [{ stage: 'new', hours: 10 }],
  byType: [{ key: 'partner', contacts: 12, converted: 4, conversion: 33.3 }, { key: 'none', contacts: 8, converted: 1, conversion: 12.5 }], bySource: [],
  choices: { leadTypes: ['partner', 'none'], origins: ['crm', 'web'] }, ...over,
});

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), TrendChart: ({ title }: { title: string }) => <h3>{title}</h3> }));

const data: Data = {
  from: '2026-11-13', to: '2026-12-12', days: 30, empty: false,
  series: { days: ['2026-12-11', '2026-12-12'], engagement: [10, 20], posts: [1, 1], clicks: [3, 4], contacts: [1, 2] },
  overview: { followers: 1200, followerGrowth: 45, posts: 8, engagement: 640, engagementRate: 4.25, views: 15000, linkClicks: 92, newContacts: 14, converted: 3, flaggedComments: 2, emailOpenRate: 41.5, emailClickRate: 6 },
  funnel: { steps: [{ stage: 'new', reached: 20, conversion: 100 }, { stage: 'qualified', reached: 10, conversion: 50 }, { stage: 'customer', reached: 3, conversion: 30 }], timeInStage: [{ stage: 'new', hours: 72 }] },
  content: {
    topPosts: [{ id: 'p1', title: 'Winter menu', network: 'instagram', day: '2026-12-01', engagement: 300, rate: 6.5, views: 4600, postUrl: 'https://social.example.com/p/1' }],
    byNetwork: [], byHour: Array.from({ length: 24 }, (_, h) => (h === 18 ? 50 : 1)), bestHour: 18, byWeekday: [1, 2, 3, 4, 5, 9, 1], bestWeekday: 5,
    byStatus: [{ key: 'published', count: 8 }], byFormat: [{ key: 'image', count: 6 }, { key: 'video', count: 2 }],
  },
  social: { accounts: [{ id: 'c1', name: 'Main page', network: 'facebook', handle: null, followers: 1200, growth: -5, history: [null, 1200], posts: 4, engagement: 100, engagementRate: 2.5, status: 'active' }, { id: 'c2', name: null, network: 'x', handle: 'acme', followers: 7, growth: 1, history: [6, 7], posts: 0, engagement: 0, engagementRate: 0, status: 'active' }, { id: 'c3', name: null, network: 'youtube', handle: null, followers: 0, growth: 0, history: [null, null], posts: 0, engagement: 0, engagementRate: 0, status: 'active' }], sentiment: [], inboxByStatus: [{ key: 'open', count: 3 }] },
  contacts: { byOrigin: [{ key: 'crm', count: 9 }], byStage: [{ key: 'new', count: 9 }], byCity: [{ key: '', count: 9 }], total: 9, withEmail: 7, withPhone: 4, optedOut: 1 },
  automation: { runs: 12, completed: 10, partial: 1, failed: 1, successRate: 83.3, ai: { calls: 9, failed: 1, tokens: 12000, usd: 0.42, unpriced: 0, byFeature: [{ key: 'social-captions', name: 'Social captions', calls: 9, failed: 1, tokens: 12000, usd: 0.42, unpriced: 0 }], byPerson: [], byModel: [], byAgent: [{ key: 'a1', name: 'Reply agent', calls: 9, failed: 1, tokens: 12000, usd: 0.42, unpriced: 0 }] }, byWorkflow: [{ key: 'publishing', count: 12 }], enrollments: [{ key: 'active', count: 5 }], tasks: [] },
  links: [{ id: 'l1', label: 'Spring sale', clicks: 40 }],
};
const insights = { insights: [{ key: 'approvals', severity: 'warning', text: '3 posts are waiting for approval.', section: 'approvals' }], pipeline: [], links: [] };

describe('Analytics', () => {
  it('shows the overview with insights that open their section', async () => {
    mockApi({ [`GET ${API}/analytics`]: data, [`GET ${API}/insights`]: insights });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    expect(await screen.findByText('1,200')).toBeInTheDocument();
    expect(screen.getByText('+45 in 30 days')).toBeInTheDocument();
    expect(screen.getByText('4.3% of views')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Day by day' })).toBeInTheDocument();
    expect(screen.getByText('Spring sale')).toBeInTheDocument();
    expect(await screen.findByText('3 posts are waiting for approval.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open' })).toHaveAttribute('href', '/o/acme/approvals');
  });

  it('asks again for another window and networks', async () => {
    const api = mockApi({ [`GET ${API}/analytics`]: data, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    await screen.findByText('1,200');
    await userEvent.click(screen.getByRole('button', { name: '7 days' }));
    await userEvent.click(screen.getByRole('button', { name: 'Instagram' }));
    await vi.waitFor(() => {
      expect(api.to(`GET ${API}/analytics`).at(-1)?.query.get('networks')).toBe('instagram');
    });
    const week = api.to(`GET ${API}/analytics`).at(-1)!.query;
    const days = (Date.parse(week.get('to')!) - Date.parse(week.get('from')!)) / 86_400_000 + 1;
    expect(days).toBe(7);
  });

  it('takes days of their own, once they are in order', async () => {
    const api = mockApi({ [`GET ${API}/analytics`]: data, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: '90 days' }));
    await userEvent.click(screen.getByRole('button', { name: '90 days' }));
    await userEvent.click(screen.getByRole('button', { name: 'Own days' }));
    fireEvent.change(screen.getByLabelText('To'), { target: { value: '2026-03-31' } });
    const asked = () => api.to(`GET ${API}/analytics`).at(-1)!.query;
    expect(screen.getAllByText('The first day is after the last one')).toHaveLength(2);
    expect(asked().get('to')).not.toBe('2026-03-31');
    fireEvent.change(screen.getByLabelText('From'), { target: { value: '2026-03-01' } });
    await vi.waitFor(() => expect([asked().get('from'), asked().get('to')]).toEqual(['2026-03-01', '2026-03-31']));
    await userEvent.click(screen.getByRole('button', { name: '30 days' }));
    expect(screen.queryByLabelText('From')).toBeNull();
  });

  it('moves between the tabs', async () => {
    mockApi({ [`GET ${API}/analytics`]: data, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    await screen.findByText('1,200');
    await userEvent.click(screen.getByRole('tab', { name: 'Funnel' }));
    expect(screen.getByText(/10 · 50% of the step before/)).toBeInTheDocument();
    expect(screen.getByText('3 days')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Content' }));
    expect(screen.getByText('18:00')).toBeInTheDocument();
    expect(screen.getByText('Saturday')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Winter menu' })).toHaveAttribute('href', 'https://social.example.com/p/1');
    await userEvent.click(screen.getByRole('tab', { name: 'Social' }));
    expect(screen.getByRole('cell', { name: 'Main page · Facebook' })).toBeInTheDocument();
    expect(screen.getByText('-5')).toBeInTheDocument();
    // An account nobody counted yet has no chart.
    expect(screen.getByRole('cell', { name: 'Account · YouTube' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Followers of Main page · Facebook' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Account' }));
    expect(screen.getAllByRole('option')).toHaveLength(2);
    await userEvent.click(screen.getByRole('option', { name: 'acme · X' }));
    expect(screen.getByRole('heading', { name: 'Followers of acme · X' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Contacts' }));
    expect(screen.getByText('Not set')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Automation' }));
    expect(screen.getByText('83.3%')).toBeInTheDocument();
    expect(screen.getByText('10 completed, 1 partly')).toBeInTheDocument();
  });

  it('narrows the funnel to a lead type and a source', async () => {
    const api = mockApi({ [`GET ${API}/analytics`]: data, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] }, [`GET ${API}/analytics/funnel`]: (c: { query: URLSearchParams }) => funnelOf({ leadType: c.query.get('leadType') ?? '', steps: c.query.get('leadType') ? [{ stage: 'new', reached: 12, conversion: 100 }] : funnelOf().steps }) });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('tab', { name: 'Funnel' }));
    expect(await screen.findByText('20 contacts, 4 lost')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'By lead type' })).toHaveTextContent('partner');
    expect(screen.getByRole('table', { name: 'By lead type' })).toHaveTextContent('Not set');
    expect(screen.getByText('None yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Lead type' }));
    await userEvent.click(await screen.findByRole('option', { name: 'partner' }));
    await vi.waitFor(() => expect(api.to(`GET ${API}/analytics/funnel`).at(-1)?.query.get('leadType')).toBe('partner'));
    await userEvent.click(screen.getByRole('combobox', { name: 'Source' }));
    await userEvent.click(await screen.findByRole('option', { name: 'web' }));
    await vi.waitFor(() => expect(api.to(`GET ${API}/analytics/funnel`).at(-1)?.query.get('origin')).toBe('web'));
    expect((await screen.findAllByText('12')).length).toBeGreaterThan(0);
  });

  it('shows what AI cost, by agent and by feature', async () => {
    const ai = { calls: 5, failed: 0, tokens: 900, usd: 0.0042, unpriced: 2, byFeature: [{ key: 'social-check', name: '', calls: 5, failed: 0, tokens: 900, usd: 0.0042, unpriced: 2 }], byAgent: [], byPerson: [], byModel: [] };
    mockApi({ [`GET ${API}/analytics`]: { ...data, automation: { ...data.automation, ai } }, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('tab', { name: 'Automation' }));
    expect(screen.getAllByText('$0.0042').length).toBeGreaterThan(0);
    expect(screen.getByText('5 calls, 900 tokens, 2 without a price')).toBeInTheDocument();
    expect(screen.getByText('Social check')).toBeInTheDocument();
    expect(screen.getByText('$0.0042 + 2 without a price')).toBeInTheDocument();
    expect(screen.getByRole('table', { name: 'AI cost by feature' })).toBeInTheDocument();
    expect(screen.getAllByText('None yet.').length).toBeGreaterThan(0);
  });

  it('shows the AI cost of each agent', async () => {
    mockApi({ [`GET ${API}/analytics`]: data, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('tab', { name: 'Automation' }));
    expect(screen.getByText('Reply agent')).toBeInTheDocument();
    expect(screen.getAllByText('$0.42')).toHaveLength(3);
    expect(screen.getByText('9 calls, 12,000 tokens')).toBeInTheDocument();
  });

  it('says when the window is empty', async () => {
    mockApi({ [`GET ${API}/analytics`]: { ...data, empty: true }, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    expect(await screen.findByText('Nothing in this window yet. Pick a longer window or connect a social account.')).toBeInTheDocument();
  });

  it('says when the analytics cannot load', async () => {
    mockApi({ [`GET ${API}/analytics`]: { status: 500, body: { error: 'Database is down' } }, [`GET ${API}/insights`]: { insights: [], pipeline: [], links: [] } });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    expect(await screen.findByText(/Could not load these analytics/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

const sparse: Data = {
  ...data,
  overview: { ...data.overview, followerGrowth: -12 },
  links: [{ id: 'l2', label: null, clicks: 1 }],
  funnel: { steps: [], timeInStage: [] },
  content: { ...data.content, topPosts: [{ id: 'p2', title: null, network: null, day: '2026-12-01', engagement: 1, rate: 0, views: null, postUrl: null }, { id: 'p3', title: null, network: 'x', day: '2026-12-02', engagement: 1, rate: 1, views: null, postUrl: 'https://social.example.com/p/3' }], bestHour: null, bestWeekday: null, byStatus: [{ key: '', count: 0 }], byFormat: [] },
  social: { accounts: [], sentiment: [], inboxByStatus: [] },
};
const noInsights = { insights: [], pipeline: [], links: [] };

describe('Analytics, more', () => {
  it('shows sparse figures and empty tables on every tab', async () => {
    mockApi({ [`GET ${API}/analytics`]: sparse, [`GET ${API}/insights`]: noInsights });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    expect(await screen.findByText('-12 in 30 days')).toBeInTheDocument();
    expect(screen.getByText('Untitled link')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Funnel' }));
    expect(screen.getByText('No contacts in this window.')).toBeInTheDocument();
    expect(screen.queryByText('Average time in each stage')).toBeNull();
    await userEvent.click(screen.getByRole('tab', { name: 'Content' }));
    expect(screen.getAllByText('—')).toHaveLength(4);
    expect(screen.getAllByText('Untitled post')).toHaveLength(2);
    expect(screen.getByRole('link', { name: 'Untitled post' })).toHaveAttribute('href', 'https://social.example.com/p/3');
    expect(screen.getByText('Not set')).toBeInTheDocument();
    expect(screen.getByText('None yet.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Social' }));
    expect(screen.getByText('No social accounts yet.')).toBeInTheDocument();
  });

  it('handles a funnel that starts at zero, short stages, odd weekdays and unnamed accounts', async () => {
    const odd: Data = {
      ...data,
      funnel: { steps: [{ stage: 'new', reached: 0, conversion: 0 }, { stage: 'won-back', reached: 0, conversion: 0 }], timeInStage: [{ stage: 'new', hours: 5 }] },
      content: { ...data.content, topPosts: [], bestWeekday: 9 },
      social: { ...data.social, accounts: [
        { id: 'a1', name: null, network: 'x', handle: '@acme', followers: 1, growth: 0, history: [], posts: 0, engagement: 0, engagementRate: 0, status: null },
        { id: 'a2', name: null, network: null, handle: null, followers: 1, growth: 2, history: [], posts: 0, engagement: 0, engagementRate: 0, status: null },
      ] },
    };
    mockApi({ [`GET ${API}/analytics`]: odd, [`GET ${API}/insights`]: noInsights });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('tab', { name: 'Funnel' }));
    expect(screen.getByText('Won back')).toBeInTheDocument();
    expect(screen.getByText('5 hours')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Content' }));
    expect(screen.getByText('No published posts in this window.')).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Social' }));
    expect(screen.getByText('@acme · X')).toBeInTheDocument();
    expect(screen.getByText('Account · —')).toBeInTheDocument();
    expect(screen.getByText('+0')).toBeInTheDocument();
  });

  it('toggles networks and the window, and shows insights without a section link', async () => {
    const api = mockApi({
      [`GET ${API}/analytics`]: data,
      [`GET ${API}/insights`]: { insights: [{ key: 'a', severity: 'info', text: 'All good.', section: null }, { key: 'b', severity: 'success', text: 'Clicks are up.', section: 'analytics' }], pipeline: [], links: [] },
    });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    expect(await screen.findByText('Clicks are up.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: '30 days' }));
    expect(screen.getByRole('button', { name: '30 days' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'Instagram' }));
    await userEvent.click(screen.getByRole('button', { name: 'X' }));
    await vi.waitFor(() => expect(api.to(`GET ${API}/analytics`).at(-1)?.query.get('networks')).toBe('instagram,x'));
    await userEvent.click(screen.getByRole('button', { name: 'Instagram' }));
    await vi.waitFor(() => expect(api.to(`GET ${API}/analytics`).at(-1)?.query.get('networks')).toBe('x'));
    await userEvent.click(screen.getByRole('button', { name: 'All networks' }));
    await vi.waitFor(() => expect(api.to(`GET ${API}/analytics`).at(-1)?.query.get('networks')).toBeNull());
    expect(screen.queryByRole('button', { name: 'All networks' })).toBeNull();
  });

  it('tries again after a failed load', async () => {
    let fail = true;
    mockApi({ [`GET ${API}/analytics`]: () => (fail ? { status: 500, body: { error: 'Database is down' } } : data), [`GET ${API}/insights`]: noInsights });
    renderPage(<Analytics title="Analytics" />, { definition, session: member });
    expect(await screen.findByText(/Database is down/)).toBeInTheDocument();
    fail = false;
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('1,200')).toBeInTheDocument();
  });
});
