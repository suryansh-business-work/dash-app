import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, owner } from '../fixtures.ts';
import type { Planner, PostRow } from './api.ts';
import { choose, detail, dismiss, planner, post } from './fixtures.ts';
import { Posts } from './Posts.tsx';

const ROWS: PostRow[] = [
  post('p1', { title: 'Launch', status: 'scheduled', scheduledAt: '2999-01-04T04:00:00Z', labels: ['launch'] }, { score: 50, stale: true }),
  post('p2', { title: 'Offer', status: 'draft', likes: 3, comments: 2 }, { score: 90 }),
  post('p3', { title: 'Old', status: 'failed', network: 'x', error: 'No' }),
];
const open = (routes: Record<string, unknown> = {}, p: Planner = planner, path = '/o/acme/posts') => {
  const api = mockApi({ [`GET ${API}/planner`]: p, [`GET ${API}/planner/posts`]: { items: ROWS }, [`GET ${API}/planner/posts/p2`]: detail({}, { post: ROWS[1] }), ...routes });
  renderPage(<Posts title="Social posts" />, { definition, session: owner, path });
  return api;
};
const press = async (name: string | RegExp, scope?: HTMLElement) => userEvent.click(await (scope ? within(scope) : screen).findByRole('button', { name }));
const tick = async (...names: string[]) => {
  for (const n of names) await userEvent.click(await screen.findByRole('checkbox', { name: `Select ${n}` }));
};

describe('Social posts', () => {
  it('says when they cannot load and tries again', async () => {
    const api = open({ [`GET ${API}/planner/posts`]: { status: 500, body: { error: 'Posts are away' } } });
    expect(await screen.findByText('Posts are away')).toBeInTheDocument();
    api.set(`GET ${API}/planner/posts`, { items: [] });
    await press('Try again');
    expect(await screen.findByText('No posts here.')).toBeInTheDocument();
  });

  it('shows goals, figures and scores, and a tab for each status', async () => {
    open();
    expect(await screen.findByText('1 of 3')).toBeInTheDocument();
    expect(screen.getByText('1 more planned')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('columnheader', { name: 'Labels' })).getAllByRole('button')[0]!);
    expect(screen.getByText('launch')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Quality before the last change: 50 out of 100' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Quality: 90 out of 100' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /Queue/ }));
    expect(await screen.findByText('Launch')).toBeInTheDocument();
    expect(screen.queryByText('Offer')).toBeNull();
  });

  it('sorts the posts by quality, best first, and by status', async () => {
    open();
    await press('Quality');
    const titles = () => screen.getAllByRole('row').slice(1).map((r) => ['Launch', 'Offer', 'Old'].find((n) => within(r).queryByText(n)));
    expect(titles().indexOf('Offer')).toBeLessThan(titles().indexOf('Launch'));
    await press('Status');
    expect(titles()).toEqual(['Offer', 'Old', 'Launch']);
  });

  it('can also show the text, views and problem of each post', async () => {
    open();
    await press('Columns');
    for (const name of ['Views', 'Text', 'Problem']) await userEvent.click(await screen.findByRole('menuitemcheckbox', { name }));
    await userEvent.keyboard('{Escape}');
    for (const name of [/Views/, /Text/, /Problem/]) expect(await screen.findByRole('columnheader', { name })).toBeInTheDocument();
    localStorage.clear();
  });

  it('opens a post, changes it from there and comes back to the list', async () => {
    const api = open({ [`GET ${API}/m/campaigns`]: { items: [] }, [`GET ${API}/planner/times`]: { times: [] }, [`PUT ${API}/planner/posts/p2`]: { post: {} } });
    await userEvent.click(await screen.findByText('Offer'));
    const drawer = await screen.findByRole('dialog', { name: 'Offer' });
    await press('Change', drawer);
    await press('Save post');
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/planner/posts/p2`)).toHaveLength(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByText('Offer'));
    await press('Close', await screen.findByRole('dialog', { name: 'Offer' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('starts a new post from the calendar\'s link, and closes it', async () => {
    open({ [`GET ${API}/m/campaigns`]: { items: [] } }, planner, '/o/acme/posts?write=');
    const dialog = await screen.findByRole('dialog', { name: 'New post' });
    await press('Cancel', dialog);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('New post');
    expect(await screen.findByRole('dialog', { name: 'New post' })).toBeInTheDocument();
  });

  it('stops publishing with a reason and starts it again', async () => {
    const api = open({ [`POST ${API}/planner/guard`]: { status: 422, body: { error: 'Check it', fields: { reason: 'Say why' } } } });
    await press('Stop publishing');
    const dialog = await screen.findByRole('dialog');
    await press('Stop publishing', dialog);
    expect(await within(dialog).findByText('Say why')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Why'), 'Wrong price');
    api.set(`POST ${API}/planner/guard`, {});
    api.set(`GET ${API}/planner`, { ...planner, accounts: [], goals: [], guard: { paused: true, reason: 'Wrong price', by: 'owner@acme.com', at: '2026-12-20T10:00:00Z' } });
    await press('Stop publishing', dialog);
    expect(await screen.findByText(/Publishing is stopped since .* by owner@acme.com: Wrong price/)).toBeInTheDocument();
    expect(screen.getByText(/No social account is added yet/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/planner/guard`)[1]?.body).toEqual({ paused: true, reason: 'Wrong price' });
    await dismiss('Publishing is stopped.');
    await press('Start again');
    expect(await screen.findByText('Publishing goes on.')).toBeInTheDocument();
  });

  it('gives a member of a team with approval only what they may do', async () => {
    open({}, { ...planner, manager: false, settings: { ...planner.settings, approvalRequired: true }, guard: { paused: true, reason: 'Holiday', by: 'o', at: '2026-12-20T10:00:00Z' } });
    await screen.findByText(/Holiday/);
    expect(screen.queryByRole('button', { name: 'Start again' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Settings' })).toBeNull();
    await tick('Offer');
    expect(screen.getByRole('button', { name: 'Send for approval' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Publish now' })).toBeNull();
  });

  it('changes many posts and says which could not', async () => {
    const api = open({
      [`POST ${API}/planner/bulk`]: { done: 1, failed: 1, results: [{ id: 'p1', ok: true }, { id: 'p2', ok: false, message: 'Pick a later time.' }] },
      [`POST ${API}/planner/check`]: { done: 1, failed: 0, results: [] },
    });
    const bulk = () => api.to(`POST ${API}/planner/bulk`).at(-1)?.body;
    await tick('Launch', 'Offer');
    await press('Plan');
    let dialog = await screen.findByRole('dialog', { name: 'Plan 2 posts' });
    await press('Change them', dialog);
    expect(await within(dialog).findByText('Pick when the first one goes out')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('First one goes out'), { target: { value: '2999-01-01T10:00' } });
    await userEvent.clear(within(dialog).getByLabelText('Hours between two posts'));
    await userEvent.type(within(dialog).getByLabelText('Hours between two posts'), '3');
    await press('Change them', dialog);
    expect(await screen.findByText('1 post changed. 1 could not: Pick a later time.')).toBeInTheDocument();
    expect(bulk()).toEqual({ ids: ['p1', 'p2'], action: 'schedule', at: new Date('2999-01-01T10:00').toISOString(), gap_hours: 3 });

    api.set(`POST ${API}/planner/bulk`, { done: 1, failed: 0, results: [] });
    await tick('Offer');
    await press('Move');
    dialog = await screen.findByRole('dialog', { name: 'Move 1 post' });
    await userEvent.clear(within(dialog).getByLabelText('How far'));
    await userEvent.type(within(dialog).getByLabelText('How far'), '-2');
    await choose('Unit', 'hours', dialog);
    await press('Change them', dialog);
    expect(await screen.findByText('1 post changed.')).toBeInTheDocument();
    expect(bulk()).toEqual({ ids: ['p2'], action: 'shift', amount: -2, unit: 'hours' });

    await tick('Offer');
    await press('Label');
    dialog = await screen.findByRole('dialog', { name: 'Label 1 post' });
    await userEvent.type(within(dialog).getByLabelText('Add labels'), 'offer{Enter}');
    await userEvent.type(within(dialog).getByLabelText('Take labels off'), 'launch{Enter}');
    await press('Change them', dialog);
    await waitFor(() => expect(bulk()).toEqual({ ids: ['p2'], action: 'labels', add: ['offer'], remove: ['launch'] }));
  });

  it('runs the other changes straight away, asking first where it matters', async () => {
    const api = open({
      [`POST ${API}/planner/bulk`]: { done: 1, failed: 0, results: [] },
      [`POST ${API}/planner/check`]: { done: 0, failed: 1, results: [{ id: 'p2', ok: false, message: 'AI is off' }] },
    });
    const actions = () => api.to(`POST ${API}/planner/bulk`).map((c) => (c.body as { action: string }).action);
    await tick('Offer');
    await press('Check with AI');
    expect(await screen.findByText('0 posts checked. 1 could not: AI is off')).toBeInTheDocument();
    await tick('Offer');
    await press('Publish now');
    await press('Cancel', await screen.findByRole('dialog'));
    expect(actions()).toEqual([]);
    await tick('Offer');
    await press('Publish now');
    await press('Publish', await screen.findByRole('dialog'));
    expect(await screen.findByText('1 post on the way.')).toBeInTheDocument();
    await tick('Offer');
    await press('Delete');
    expect(await screen.findByText('Delete 1 post? What is out stays on its network.')).toBeInTheDocument();
    await press('Delete', await screen.findByRole('dialog'));
    await waitFor(() => expect(actions()).toEqual(['publish', 'delete']));
    await tick('Launch', 'Offer');
    await press('Delete');
    expect(await screen.findByText('Delete 2 posts? What is out stays on its network.')).toBeInTheDocument();
  });

  it('shows the quality of what is planned and opens a post from there', async () => {
    const weak = { id: 'p2', title: 'Offer', network: 'instagram', score: 50, scheduledAt: null, weakest: null };
    open({ [`GET ${API}/planner/quality`]: { checked: 1, average: 50, low: 1, minScore: 70, byParameter: [], byNetwork: [], improveFirst: [weak], unchecked: 0, checkNext: [] } });
    await screen.findByText('Offer');
    await press('Quality report');
    await press('Open Offer');
    expect(await screen.findByRole('dialog', { name: 'Offer' })).toBeInTheDocument();
  });

  it('saves the settings', async () => {
    const fields = { voice: 'Too long', parameters: 'List one', minScore: 'Pick a score', labels: 'Too many', labelColors: 'Pick a colour', goals: 'Pick 1 to 100', times: 'Use a time', hashtagGroups: 'Name it' };
    const api = open({ [`PUT ${API}/planner`]: { status: 422, body: { error: 'Check', fields } } });
    await press('Settings');
    const dialog = await screen.findByRole('dialog', { name: 'Planner settings' });
    const field = (label: string) => within(dialog).getByLabelText(label);
    const write = (label: string, value: string) => fireEvent.change(field(label), { target: { value } });
    for (const name of ['AI checks', 'Post labels', 'Posts a week', 'Posting times', 'Hashtag groups']) await press(name, dialog);
    await press('Save', dialog);
    for (const text of Object.values(fields)) expect(await within(dialog).findByText(text)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('switch', { name: /approval/ }));
    await userEvent.click(within(dialog).getByRole('switch', { name: /by itself/ }));
    write('How your captions sound', 'Short');
    write('What the AI checks', 'Clear\n \nTrue');
    write('Lowest good score', '60');
    write('Labels', '');
    expect(within(dialog).queryByRole('group', { name: 'Colours of labels' })).toBeNull();
    write('Labels', 'one, two');
    write('Colour of one', '#ff0000');
    write('Colour of two', '#00aa00');
    await press('No colour for one', dialog);
    write('Instagram', '');
    write('X', '4');
    await press('Add a time', dialog);
    await choose('Day 2', 'Friday', dialog);
    write('Time 2', '18:30');
    await choose('Network 2', 'X', dialog);
    await press('Add a group', dialog);
    write('Group name 2', 'Sale');
    write('Hashtags 2', '#sale #now');
    api.set(`PUT ${API}/planner`, planner.settings);
    await press('Save', dialog);
    expect(await screen.findByText('Settings saved.')).toBeInTheDocument();
    expect(api.to(`PUT ${API}/planner`)[1]?.body).toEqual({
      approvalRequired: true, voice: 'Short', parameters: ['Clear', 'True'], minScore: 60, autoCheck: true, labels: ['one', 'two'], labelColors: { launch: '#1565c0', two: '#00aa00' }, goals: { x: 4 }, version: 2,
      times: [{ weekday: 1, time: '09:30', network: '' }, { weekday: 5, time: '18:30', network: 'x' }],
      hashtagGroups: [{ name: 'Brand', tags: ['acme', 'new'] }, { name: 'Sale', tags: ['sale', 'now'] }],
    });
  }, 15_000);

  it('finds ideas, keeps one and writes a post from another', async () => {
    let ideas: unknown = [];
    const api = open({ [`GET ${API}/m/campaigns`]: { items: [] }, [`GET ${API}/planner/times`]: { times: [] }, [`POST ${API}/planner/ideas`]: () => ({ ideas }), [`POST ${API}/m/content`]: {} });
    await press('Find ideas');
    const dialog = await screen.findByRole('dialog', { name: 'Ideas from the AI' });
    await userEvent.type(within(dialog).getByLabelText('Topic'), 'Winter');
    await choose('How many', '3', dialog);
    await press('Find ideas', dialog);
    expect(await within(dialog).findByText('The AI found nothing new. Try another topic.')).toBeInTheDocument();
    ideas = [{ title: 'Warm drinks', brief: 'Three recipes', channel: 'instagram' }, { title: 'Snow', brief: 'A photo', channel: '' }];
    await press('Find others', dialog);
    expect(await within(dialog).findByText('For Instagram')).toBeInTheDocument();
    await press('Keep for later: Warm drinks', dialog);
    expect(await screen.findByText('Kept under Content.')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Kept: Warm drinks' })).toBeDisabled();
    await press('Keep for later: Snow', dialog);
    await waitFor(() => expect(api.to(`POST ${API}/m/content`).map((c) => (c.body as { values: unknown }).values)).toEqual([
      { title: 'Warm drinks', brief: 'Three recipes', status: 'idea', channel: 'instagram', format: 'social-post' },
      { title: 'Snow', brief: 'A photo', status: 'idea', channel: 'website', format: 'social-post' },
    ]));
    expect(api.to(`POST ${API}/planner/ideas`)[0]?.body).toEqual({ topic: 'Winter', count: 3 });
    await press('Write the post: Snow', dialog);
    expect(await screen.findByLabelText('What is the post about?')).toHaveValue('A photo');
    expect(screen.getByLabelText('Title')).toHaveValue('Snow');
  });
});
