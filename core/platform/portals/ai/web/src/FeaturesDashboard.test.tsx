import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { FeatureDetail, FeaturesDashboard as Dash } from './api.ts';
import { FeaturesDashboard } from './FeaturesDashboard.tsx';
import { API, call, callDetail, days, FAILED, feature, group, member, pageOf, show } from './fixtures.ts';

const dash = (over: Partial<Dash> = {}): Dash => ({
  rangeDays: 30,
  totals: { featuresTotal: 2, featuresEnabled: 1, featuresUsed: 1, calls: 40, failedCalls: 2, skippedCalls: 1, totalTokens: 4000, costUsd: 0.00036, avgDurationMs: 700, unpricedCalls: 3 },
  areas: [{ area: 'support', features: 2, enabled: 1, calls: 40, failedCalls: 2, totalTokens: 4000, costUsd: 0.00036, avgDurationMs: 700 }],
  daily: days(),
  features: [feature(), feature({ id: 'f2', key: 'hr.summary', name: 'HR summary', area: 'hr', enabled: false, calls: 0, costUsd: 0 })],
  ...over,
});
const detail: FeatureDetail = {
  rangeDays: 30, feature: feature(), daily: days(), byModel: [group('gpt-4o-mini')], byPerson: [group('asha@acme.com')], recent: [],
};

describe('AI features dashboard', () => {
  it('is for owners and admins', () => {
    mockApi({});
    show(<FeaturesDashboard title="Dashboard" />, { session: member });
    expect(screen.getByText('Only owners and admins see AI features')).toBeInTheDocument();
  });

  it('lists every feature with its totals, areas and fractions of a cent', async () => {
    mockApi({ [`GET ${API}/features/dashboard`]: dash() });
    show(<FeaturesDashboard title="Dashboard" />);
    expect(await screen.findByText('1 on, 1 used')).toBeInTheDocument();
    expect(screen.getByText('3 calls have no price')).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Features' });
    expect(within(table).getAllByText('$0.000360')).toHaveLength(1);
    expect(screen.getByText('Switched off: HR summary.')).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Calls' })).getAllByRole('row')).toHaveLength(2);
    expect(screen.getByRole('table', { name: 'Cost' })).toHaveTextContent('$0.000360');
    expect(within(table).getByRole('switch', { name: 'HR summary on' })).not.toBeChecked();
    expect(screen.getByRole('table', { name: 'Features by area' })).toHaveTextContent('Support');
  });

  it('puts the features that lead on top', async () => {
    mockApi({ [`GET ${API}/features/dashboard`]: dash({ features: [feature(), feature({ id: 'f2', name: 'HR summary', calls: 90 })] }) });
    show(<FeaturesDashboard title="Dashboard" />);
    const rows = within(await screen.findByRole('table', { name: 'Calls' })).getAllByRole('row');
    expect(rows.slice(1).map((r) => r.textContent)).toEqual(['HR summary90', 'Support reply40']);
  });

  it('asks before switching a feature off, says what people miss, and sends the switch', async () => {
    const api = mockApi({
      [`GET ${API}/features/dashboard`]: dash(),
      [`POST ${API}/features/f1/switch`]: record({ enabled: false }, { id: 'f1' }),
    });
    show(<FeaturesDashboard title="Dashboard" />);
    await userEvent.click(await screen.findByRole('switch', { name: 'Support reply on' }));
    const dialog = screen.getByRole('dialog', { name: 'Switch off Support reply?' });
    expect(within(dialog).getByText('While it is off: Replies are written by hand.')).toBeInTheDocument();
    expect(within(dialog).getByText(/the switch does not reach into other portals/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Switch off' }));
    expect(api.to(`POST ${API}/features/f1/switch`)[0]?.body).toEqual({ enabled: false });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(api.to(`GET ${API}/features/dashboard`).length).toBeGreaterThan(1);
  });

  it('opens a feature with its prompts, its people and all its calls', async () => {
    const api = mockApi({
      [`GET ${API}/features/dashboard`]: dash(), [`GET ${API}/features/f1`]: detail,
      [`GET ${API}/calls`]: pageOf([call({ status: 'failed', error: 'timeout' })]), [`GET ${API}/calls/u1`]: callDetail({ status: 'failed', error: 'timeout' }),
    });
    show(<FeaturesDashboard title="Dashboard" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Support reply' }));
    expect(await screen.findByRole('link', { name: 'Reply system prompt (system, edited)' })).toHaveAttribute('href', '/o/acme/prompts?prompt=p1');
    expect(screen.getByRole('table', { name: 'Feature calls by person' })).toHaveTextContent('asha@acme.com');
    await userEvent.click(await within(screen.getByRole('table', { name: 'Model calls' })).findByText('Failed'));
    expect(await within(screen.getByRole('dialog')).findByText('timeout')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
    expect(api.to(`GET ${API}/calls`)[0]?.query.get('feature')).toBe('f1');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Back to all features' }));
    expect(await screen.findByRole('table', { name: 'Features' })).toBeInTheDocument();
  });

  it('says when there are no features yet', async () => {
    mockApi({ [`GET ${API}/features/dashboard`]: dash({ features: [], areas: [] }) });
    show(<FeaturesDashboard title="Dashboard" />);
    expect(await screen.findByText(/^No AI features yet\./)).toBeInTheDocument();
    expect(screen.getByText('No features yet.')).toBeInTheDocument();
  });

  it('asks before switching a feature on, and can be cancelled', async () => {
    const api = mockApi({ [`GET ${API}/features/dashboard`]: dash({ totals: { ...dash().totals, unpricedCalls: 0 } }) });
    show(<FeaturesDashboard title="Dashboard" />);
    await userEvent.click(await screen.findByRole('switch', { name: 'HR summary on' }));
    const dialog = screen.getByRole('dialog', { name: 'Switch on HR summary?' });
    expect(within(dialog).getByText('Calls of this feature reach the model again and cost money again.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(api.to(`POST ${API}/features/f2/switch`)).toHaveLength(0);
    expect(screen.queryByText(/calls have no price/)).not.toBeInTheDocument();
  });

  it('says nothing about what people miss when a feature has no note for it', async () => {
    mockApi({ [`GET ${API}/features/dashboard`]: dash({ features: [feature({ whenOff: '' })] }) });
    show(<FeaturesDashboard title="Dashboard" />);
    await userEvent.click(await screen.findByRole('switch', { name: 'Support reply on' }));
    const dialog = screen.getByRole('dialog', { name: 'Switch off Support reply?' });
    expect(within(dialog).queryByText(/While it is off/)).not.toBeInTheDocument();
  });

  it('shows unknown areas and missing models as they are', async () => {
    mockApi({ [`GET ${API}/features/dashboard`]: dash({
      areas: [{ area: 'labs', features: 1, enabled: 0, calls: 0, failedCalls: 0, totalTokens: 0, costUsd: 0, avgDurationMs: 0 }],
      features: [feature({ area: 'labs', model: '' })],
    }) });
    show(<FeaturesDashboard title="Dashboard" />);
    expect(await screen.findByRole('table', { name: 'Features by area' })).toHaveTextContent('labs');
    const row = within(screen.getByRole('table', { name: 'Features' })).getAllByRole('row')[1]!;
    expect(row).toHaveTextContent('labs');
    expect(within(row).getAllByRole('cell')[2]).toHaveTextContent('—');
  });

  it('opens a switched-off feature and switches it on from there', async () => {
    const off = feature({
      enabled: false, area: 'labs', switchedBy: 'dev@acme.com', switchedAt: '2026-12-01T09:00:00Z',
      prompts: [{ id: 'p2', title: '', role: '', edited: false, inLibrary: false }],
    });
    const api = mockApi({
      [`GET ${API}/features/dashboard`]: dash({ features: [off] }),
      [`GET ${API}/features/f1`]: { ...detail, feature: off },
      [`GET ${API}/calls`]: pageOf([]),
      [`POST ${API}/features/f1/switch`]: record({ enabled: true }, { id: 'f1' }),
    });
    show(<FeaturesDashboard title="Dashboard" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Support reply' }));
    expect(await screen.findByText('Missing prompt (—)')).toBeInTheDocument();
    expect(screen.getByText('Off')).toBeInTheDocument();
    expect(screen.getByText(/^dev@acme\.com · /)).toBeInTheDocument();
    expect(screen.getByText('labs')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Switch on' }));
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Switch on Support reply?' })).getByRole('button', { name: 'Switch on' }));
    await waitFor(() => expect(api.to(`GET ${API}/features/f1`)).toHaveLength(2));
    expect(api.to(`POST ${API}/features/f1/switch`)[0]?.body).toEqual({ enabled: true });
  });

  it('says when a feature has no prompts and no calls yet', async () => {
    const bare = feature({ prompts: [] });
    mockApi({ [`GET ${API}/features/dashboard`]: dash({ features: [bare] }), [`GET ${API}/features/f1`]: { ...detail, feature: bare, byPerson: [], byModel: [] }, [`GET ${API}/calls`]: pageOf([]) });
    show(<FeaturesDashboard title="Dashboard" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Support reply' }));
    expect(await screen.findByText('No calls match.')).toBeInTheDocument();
    expect(screen.getAllByText('No calls in this period.')).toHaveLength(2);
    expect(screen.queryByText(/system prompt/)).not.toBeInTheDocument();
  });

  it('shows a failed load of the dashboard', async () => {
    mockApi({ [`GET ${API}/features/dashboard`]: FAILED });
    show(<FeaturesDashboard title="Dashboard" />);
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('shows a failed load of a feature', async () => {
    mockApi({ [`GET ${API}/features/dashboard`]: dash(), [`GET ${API}/features/f1`]: FAILED });
    show(<FeaturesDashboard title="Dashboard" />);
    await userEvent.click(await screen.findByRole('button', { name: 'Support reply' }));
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});
