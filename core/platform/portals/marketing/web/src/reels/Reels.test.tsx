import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import { choose } from '../planner/fixtures.ts';
import type { AllResults } from './api.ts';
import { detail, reel, timeline } from './fixtures.ts';
import { Reels } from './Reels.tsx';

vi.setConfig({ testTimeout: 40_000 });
const R = `${API}/reels`;
const m = (views: number, rate: number | null) => ({ views, likes: 2, comments: 1, shares: 0, rate });
const show = (routes: Record<string, unknown> = {}, path = '/o/acme') => {
  const api = mockApi({
    [`GET ${R}`]: { items: [reel('r1', { durationMs: 7000 }, { variants: 2 }), reel('r2', { name: 'Square', status: 'ready', platform: null, aspect: '1:1', variantOf: 'r1' }), reel('r3', { name: 'Lone', durationMs: undefined }, { variants: 1 }), reel('r4', { name: 'Single' })], total: 4 },
    [`GET ${R}/r1`]: detail(), ...routes,
  });
  renderPage(<Reels title="Reel studio" />, { definition, session: member, path });
  return api;
};
const press = async (name: string | RegExp, scope?: HTMLElement) => userEvent.click(await (scope ? within(scope) : screen).findByRole('button', { name }));

describe('The reels', () => {
  it('lists them with what each is, and narrows the list', async () => {
    const api = show();
    expect(await screen.findByText('Spring')).toBeInTheDocument();
    expect(screen.getAllByText('9:16 · 0:07.0 · Instagram')).toHaveLength(2);
    expect(screen.getByText('2 variants')).toBeInTheDocument();
    expect(screen.getByText('1 variant')).toBeInTheDocument();
    expect(screen.getByText('A variant')).toBeInTheDocument();
    expect(Object.fromEntries(api.to(`GET ${R}`).at(-1)!.query)).toEqual({ q: '', status: '' });
    await choose('Status', 'Ready');
    await userEvent.type(screen.getByLabelText('Search reels'), 'sq');
    await waitFor(() => expect(Object.fromEntries(api.to(`GET ${R}`).at(-1)!.query)).toEqual({ q: 'sq', status: 'ready' }));
  });

  it('says when there are none, and when the list is away', async () => {
    const api = show({ [`GET ${R}`]: { items: [], total: 0 } });
    expect(await screen.findByText('No reels yet. Press New reel, or Make with AI.')).toBeInTheDocument();
    api.set(`GET ${R}`, { status: 500, body: { error: 'Reels are away' } });
    await userEvent.type(screen.getByLabelText('Search reels'), 'a');
    await waitFor(() => expect(api.calls.length).toBeGreaterThan(1));
  });

  it('shows a problem when the first load fails', async () => {
    show({ [`GET ${R}`]: { status: 500, body: { error: 'Reels are away' } } });
    expect(await screen.findByText('Reels are away')).toBeInTheDocument();
  });

  it('makes a reel and opens its studio', async () => {
    const api = show({ [`POST ${R}`]: { reel: reel('r1'), timeline: timeline() } });
    await press('New reel');
    const d = await screen.findByRole('dialog', { name: 'New reel' });
    await press('Make reel', d);
    expect(await within(d).findByText('Give the reel a name')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('Name'), 'Autumn');
    await press('Make reel', d);
    expect(await screen.findByRole('button', { name: 'All reels' })).toBeInTheDocument();
    expect(api.to(`POST ${R}`)[0]?.body).toEqual({ name: 'Autumn', aspect: '9:16', platform: '', caption: '' });
  });

  it('makes a reel with AI', async () => {
    const api = show({ [`POST ${R}/ai-create`]: { reel: reel('r1'), timeline: timeline() } });
    await press('Make with AI');
    await userEvent.click(await screen.findByRole('radio', { name: 'The AI key in Integrations' }));
    await press('Continue');
    const d = await screen.findByRole('dialog', { name: 'Make a reel with AI' });
    await press('Plan it', d);
    expect(await within(d).findByText('Say what the reel is about')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('What is the reel about?'), 'Our tea');
    await press('Plan it', d);
    expect(await screen.findByRole('button', { name: 'All reels' })).toBeInTheDocument();
    expect(api.to(`POST ${R}/ai-create`)[0]?.body).toEqual({ prompt: 'Our tea', aspect: '9:16', platform: '', seconds: 30 });
  });

  it('shows how the own AI app makes one, without a key', async () => {
    const api = show();
    await press('Make with AI');
    const d = await screen.findByRole('dialog', { name: 'Who makes the reel?' });
    expect(within(d).getByRole('radio', { name: 'My own AI app, with my subscription (MCP)' })).toBeChecked();
    expect(within(d).getByLabelText('Connector address')).toHaveValue(`${window.location.origin}/mcp`);
    expect((within(d).getByLabelText('Then ask your app') as HTMLInputElement).value).toContain('create_reel_from_plan');
    expect(within(d).queryByRole('button', { name: 'Continue' })).toBeNull();
    const user = userEvent.setup();
    await user.click(within(d).getByRole('button', { name: 'Copy: Connector address' }));
    expect(await screen.findByText('Copied.')).toBeInTheDocument();
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValueOnce(new Error('no'));
    await user.click(within(d).getByRole('button', { name: 'Copy: Then ask your app' }));
    expect(await screen.findByText('It could not be copied. Select it and copy it yourself.')).toBeInTheDocument();
    await press('Done', d);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${R}/ai-create`)).toHaveLength(0);
  });

  it('opens a reel and comes back', async () => {
    show();
    await press('Open Spring');
    await userEvent.click(await screen.findByRole('button', { name: 'All reels' }));
    expect(await screen.findByRole('button', { name: 'Open Spring' })).toBeInTheDocument();
  });

  it('shows how the posted ones did', async () => {
    const results: AllResults = { count: 2, total: m(400, 1), reels: [{ id: 'r1', name: 'Spring', platform: 'instagram', metrics: m(100, 3.5), post: 'p1' }, { id: 'r2', name: 'Square', platform: null, metrics: m(0, null), post: 'p2' }] };
    const api = show({ [`GET ${R}/results`]: results });
    await userEvent.click(await screen.findByRole('tab', { name: 'Results' }));
    expect(await screen.findByText('2 reels with a post: 400 views, 2 likes, 1 comments, 0 shares.')).toBeInTheDocument();
    expect(screen.getByText(/Instagram · 100 views · 2 likes · 1 comments · 0 shares · 3.5% engagement/)).toBeInTheDocument();
    expect(screen.getByText(/0 views .* no views yet/)).toBeInTheDocument();
    api.set(`GET ${R}/results`, { reels: [], total: m(0, null), count: 0 });
    await userEvent.click(screen.getByRole('tab', { name: 'Reels' }));
    await userEvent.click(await screen.findByRole('tab', { name: 'Results' }));
    expect(await screen.findByText(/^No reel is linked to a post yet/)).toBeInTheDocument();
  });

  it('says when the results are away', async () => {
    show({ [`GET ${R}/results`]: { status: 500, body: { error: 'Results are away' } } });
    await userEvent.click(await screen.findByRole('tab', { name: 'Results' }));
    expect(await screen.findByText('Results are away')).toBeInTheDocument();
  });
});

describe('The variant and rename forms', () => {
  it('are checked before they are sent', async () => {
    const api = show({ [`PUT ${R}/r1`]: { reel: reel('r1', { name: 'Summer' }), timeline: timeline() }, [`POST ${R}/r1/variants`]: { reel: reel('r2'), timeline: timeline() } }, '/o/acme?reel=r1');
    await press('Rename');
    const d = await screen.findByRole('dialog', { name: 'Rename the reel' });
    await userEvent.clear(within(d).getByLabelText('Name'));
    await press('Save', d);
    expect(await within(d).findByText('Give the reel a name')).toBeInTheDocument();
    await userEvent.type(within(d).getByLabelText('Name'), 'Summer');
    await press('Save', d);
    expect(await screen.findByText('Summer')).toBeInTheDocument();
    expect(api.to(`PUT ${R}/r1`)[0]?.body).toEqual({ name: 'Summer' });
  });
});

describe('Closing the dialogs', () => {
  it('leaves the list as it was', async () => {
    show();
    await press('New reel');
    await press('Cancel', await screen.findByRole('dialog', { name: 'New reel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Make with AI');
    await userEvent.click(await screen.findByRole('radio', { name: 'The AI key in Integrations' }));
    await press('Continue');
    await press('Cancel', await screen.findByRole('dialog', { name: 'Make a reel with AI' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
