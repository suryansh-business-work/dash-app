import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member, owner } from '../fixtures.ts';
import { choose, detail as postDetail, planner, post } from '../planner/fixtures.ts';
import { Campaigns } from './Campaigns.tsx';

vi.setConfig({ testTimeout: 30_000 });

const C = `${API}/campaigns/c1`;
const W = `${API}/social-campaigns/c1`;
const none = { likes: null, comments: null, shares: null, views: null };
const launched = { launchedAt: '2026-12-01T10:00:00.000Z' };
const row = (id: string, values: Parameters<typeof post>[1], problems: string[] = []) => ({ ...post(id, values), problems });
const menu = row('p1', { title: 'First menu', text: 'Soup', scheduledAt: '2999-01-04T04:00:00Z' });
const room = row('p2', { title: 'The room', text: 'Look' }, ['Instagram needs an image or a video']);
const lost = row('p3', { title: 'Doors open', network: 'x', status: 'failed', error: 'Too long' });
const campaign = (values: object = {}) => record({ name: 'Opening', goal: 'Ten bookings', channel: 'social', status: 'planned', ...values }, { id: 'c1' });
const view = (values: object, posts: unknown[], more: object = {}) => ({
  campaign: campaign(values), posts, networks: [], links: [], approvals: [], figures: { posts: posts.length, published: 0, waiting: posts.length, failed: 0, ...none }, ...more,
});
const open = (answer: unknown, routes: Record<string, unknown> = {}, session = owner, path = '/o/acme/campaigns?campaign=c1') => {
  const api = mockApi({
    [`GET ${C}/detail`]: { campaign: campaign(), counts: {}, leftOut: [], failures: [], links: [], buttons: [], devices: [], machineOpens: 0, quietNow: false },
    [`GET ${W}`]: answer, [`GET ${API}/planner`]: planner, [`GET ${API}/m/campaigns`]: { items: [campaign()] }, [`GET ${API}/planner/times`]: { times: [] }, ...routes,
  });
  renderPage(<Campaigns title="Campaigns" />, { definition, session, path });
  return api;
};
const press = async (name: string | RegExp, scope: HTMLElement = document.body) => userEvent.click(await within(scope).findByRole('button', { name }));
const dialog = (name: string | RegExp) => screen.findByRole('dialog', { name });
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

describe('A social campaign', () => {
  it('is made from the campaigns page, renamed and copied', async () => {
    const api = open(view({}, []), { [`POST ${API}/m/campaigns`]: campaign(), [`PUT ${API}/m/campaigns/c1`]: campaign(), [`POST ${C}/duplicate`]: { campaign: record({}, { id: 'c1' }) }, [`GET ${API}/campaigns/dashboard`]: { status: 500, body: { error: 'No figures' } } }, owner, '/o/acme/campaigns');
    await press('New social campaign');
    const make = await dialog('New social campaign');
    await press('Make the campaign', make);
    expect(await within(make).findByText('Give the campaign a name')).toBeInTheDocument();
    await press('Cancel', make);
    await gone();
    await press('New social campaign');
    await userEvent.type(await screen.findByLabelText('Name'), 'Opening');
    await press('Make the campaign');
    expect(await screen.findByRole('heading', { name: 'Opening' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/m/campaigns`)[0]?.body).toEqual({ values: { name: 'Opening', goal: null, channel: 'social', status: 'planned' } });
    expect(await screen.findByText('No posts yet. Write the first one.')).toBeInTheDocument();
    for (const name of ['Launch', 'Ask for approval', 'Set the times']) expect(screen.queryByRole('button', { name })).toBeNull();

    await press('Edit');
    await userEvent.type(await screen.findByLabelText('Goal (optional)'), ' a day');
    await press('Save');
    await gone();
    expect(api.to(`PUT ${API}/m/campaigns/c1`)[0]?.body).toMatchObject({ values: { name: 'Opening', goal: 'Ten bookings a day', channel: 'social' } });
    await press('Duplicate');
    expect(await screen.findByText('Copied. This is the new campaign.')).toBeInTheDocument();
    await press('Back to campaigns');
    expect(await screen.findByRole('button', { name: 'New social campaign' })).toBeInTheDocument();
  });

  it('gets posts that are written here or taken from the planner', async () => {
    const free = [post('f1', { title: 'Old idea' }), post('f2', { title: 'Busy', campaign: 'c9' }), post('f3', { title: 'Out', status: 'published' })];
    const api = open(view({}, [menu, room]), {
      [`POST ${API}/planner/posts`]: { posts: [] }, [`GET ${API}/planner/posts`]: { items: free }, [`POST ${W}/posts`]: view({}, [menu]),
    });
    expect(await screen.findByText('1 post is not ready. See what each still needs below.')).toBeInTheDocument();
    expect(screen.getByText('Instagram needs an image or a video')).toBeInTheDocument();
    await press('Status');
    expect(screen.getByRole('button', { name: 'Launch' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Ask for approval' })).toBeDisabled();

    await press('Write a post');
    const write = await dialog('New post');
    await userEvent.type(within(write).getByLabelText('Title'), 'Last one');
    await userEvent.click(within(write).getByRole('checkbox', { name: 'X' }));
    await press('Create post', write);
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/planner/posts`)[0]?.body).toMatchObject({ title: 'Last one', campaign: 'c1', action: 'draft' });

    await press('Take posts from the planner');
    const take = await dialog('Take posts from the planner');
    await press('Add them', take);
    expect(await within(take).findByText('Pick one or more posts')).toBeInTheDocument();
    await userEvent.click(within(take).getByLabelText('Posts'));
    expect(await screen.findAllByRole('option')).toHaveLength(1);
    await userEvent.click(screen.getByRole('option', { name: 'Old idea (Instagram)' }));
    await press('Add them', take);
    expect(await screen.findByText('1 post added.')).toBeInTheDocument();
    expect(api.to(`POST ${W}/posts`)[0]?.body).toEqual({ ids: ['f1'], out: false });
    await gone();
    api.set(`GET ${API}/planner/posts`, { items: [] });
    await press('Take posts from the planner');
    expect(await screen.findByText('There are no such drafts.')).toBeInTheDocument();
    await press('Cancel');
    await gone();
    api.set(`GET ${API}/planner/posts`, { status: 500, body: { error: 'Posts are away' } });
    await press('Take posts from the planner');
    expect(await screen.findByText('Posts are away')).toBeInTheDocument();
  });

  it('gives its posts their times, takes them out and changes one', async () => {
    const api = open(view({}, [menu, room]), {
      [`POST ${W}/posts`]: view({}, [menu]), [`POST ${W}/times`]: view({}, [menu]), [`GET ${API}/planner/posts/p1`]: postDetail({}, { post: menu }), [`PUT ${API}/planner/posts/p1`]: { post: menu },
    });
    const tick = (n: string) => userEvent.click(screen.getByRole('checkbox', { name: `Select ${n}` }));
    await press('Set the times');
    const times = await dialog('Set the times of all drafts');
    await press('Set times', times);
    expect(await within(times).findByText('Pick when the first one goes out')).toBeInTheDocument();
    fireEvent.change(within(times).getByLabelText('First one goes out'), { target: { value: '2099-01-02T10:30' } });
    await press('Set times', times);
    expect(await screen.findByText('Times are set. Nothing goes out before the launch.')).toBeInTheDocument();
    await gone();
    for (const n of ['First menu', 'The room']) await tick(n);
    await press('Set times');
    await choose('How', 'At the planner\'s free posting times', await dialog('Set the time of 2 posts'));
    await press('Set times', await dialog('Set the time of 2 posts'));
    await gone();
    expect(api.to(`POST ${W}/times`).map((c) => c.body)).toEqual([{ ids: [], at: new Date('2099-01-02T10:30').toISOString(), gapHours: 24 }, { ids: ['p1', 'p2'], at: '', gapHours: 24 }]);

    await tick('The room');
    await press('Take out of the campaign');
    expect(await screen.findByText('1 post taken out and kept in the planner.')).toBeInTheDocument();
    expect(api.to(`POST ${W}/posts`)[0]?.body).toEqual({ ids: ['p2'], out: true });

    await userEvent.click(screen.getByText('First menu'));
    const drawer = await dialog('First menu');
    await press('Change', drawer);
    await press('Save post', await dialog('Change post'));
    await waitFor(() => expect(api.to(`PUT ${API}/planner/posts/p1`)).toHaveLength(1));
    await gone();
    await userEvent.click(screen.getByText('First menu'));
    await press('Close', await dialog('First menu'));
    await gone();
  });

  it('is launched by a manager after a question, and says why it could not', async () => {
    const api = open(view({}, [menu]), { [`POST ${C}/do/launch`]: { status: 422, body: { error: 'Check the form', fields: { p1: 'First menu (Instagram): Its time has passed' } } } });
    await press('Launch');
    await press('Cancel', await dialog('Launch these posts?'));
    await gone();
    await press('Launch');
    await press('Launch', await dialog('Launch these posts?'));
    expect(await screen.findByText('First menu (Instagram): Its time has passed.')).toBeInTheDocument();
    api.set(`POST ${C}/do/launch`, { status: 409, body: { error: 'Publishing is stopped: Storm' } });
    await press('Launch');
    await press('Launch', await dialog('Launch these posts?'));
    expect(await screen.findByText('Publishing is stopped: Storm')).toBeInTheDocument();
    api.set(`POST ${C}/do/launch`, {});
    api.set(`GET ${W}`, view({ status: 'active', ...launched }, [menu]));
    await press('Launch');
    await press('Launch', await dialog('Launch these posts?'));
    expect(await screen.findByText('The posts are on their way.')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Launch the new posts' })).toBeInTheDocument();
    api.set(`POST ${C}/do/pause`, {});
    api.set(`GET ${W}`, view({ status: 'paused', ...launched }, [menu]));
    await press('Pause');
    expect(await screen.findByRole('button', { name: 'Resume' })).toBeInTheDocument();
    api.set(`POST ${C}/do/cancel`, {});
    api.set(`GET ${W}`, view({ status: 'cancelled', ...launched }, [menu]));
    await press('Cancel');
    await press('Cancel campaign', await dialog('Cancel this campaign?'));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Edit' })).toBeNull());
    expect(screen.queryByRole('button', { name: /Launch/ })).toBeNull();
  });

  it('waits for approval, and a member takes it back', async () => {
    const api = open(view({}, [menu]), { [`POST ${C}/submit`]: {}, [`POST ${C}/do/withdraw`]: {}, [`GET ${API}/planner`]: { ...planner, guard: { paused: true, reason: 'Storm', by: 'a', at: '2026-12-01T10:00:00.000Z' } } }, member);
    expect(await screen.findByText('Publishing is stopped: Storm')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Launch' })).toBeNull();
    await press('Ask for approval');
    api.set(`GET ${W}`, view({ status: 'pending-approval' }, [menu]));
    await userEvent.type(await screen.findByLabelText('Note (optional)'), 'For Monday');
    await press('Ask');
    expect(await screen.findByText('It waits for approval, so its posts cannot change.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/submit`)[0]?.body).toEqual({ reviewer: '', note: 'For Monday' });
    expect(screen.queryByRole('button', { name: 'Write a post' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Approve and launch' })).toBeNull();
    await press('Take back');
    expect(await screen.findByText('Taken back. You can change it again.')).toBeInTheDocument();
  });

  it('shows a manager what waits for a yes', async () => {
    open(view({ status: 'pending-approval' }, [menu]));
    expect(await screen.findByRole('button', { name: 'Approve and launch' })).toBeEnabled();
  });

  it('adds up what the posts brought, and publishes the failed ones again', async () => {
    const figures = { posts: 2, published: 1, waiting: 0, failed: 1, likes: 1200, comments: 3, shares: null, views: 9000 };
    const api = open(view({ status: 'completed', error: '1 of 2 posts did not go out: Too long', ...launched }, [lost], {
      figures, networks: [{ ...figures, network: 'x' }], links: [{ id: 'l1', label: 'Book now', code: 'book-now', clicks: 4 }],
    }), { [`POST ${C}/do/retry`]: {} });
    expect(await screen.findByText('1 of 2 posts did not go out: Too long')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Results' }));
    const region = await screen.findByRole('region', { name: 'Results by network' });
    expect(within(region).getByRole('row', { name: 'X 1 0 1 9,000 1,200 3 —' })).toBeInTheDocument();
    expect(screen.getByText('Book now (/book-now): 4 clicks')).toBeInTheDocument();
    await press('Publish 1 failed again');
    await press('Publish again', await dialog('Publish the failed posts again?'));
    expect(await screen.findByText('The failed posts go out again.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/do/retry`)).toHaveLength(1);
  });

  it('says when it is empty or cannot load', async () => {
    const api = open({ status: 500, body: { error: 'The campaign is away' } }, {}, owner, '/o/acme/campaigns?campaign=c1&view=results');
    expect(await screen.findByText('The campaign is away')).toBeInTheDocument();
    api.set(`GET ${W}`, view({}, []));
    await press('Try again');
    expect(await screen.findByText('There are no posts yet.')).toBeInTheDocument();
    expect(screen.getByText(/Pick this campaign when you make a short link/)).toBeInTheDocument();
  });
});
