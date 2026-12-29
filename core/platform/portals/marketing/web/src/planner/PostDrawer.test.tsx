import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, owner } from '../fixtures.ts';
import type { Planner, PostDetail } from './api.ts';
import { detail, dismiss, planner } from './fixtures.ts';
import { PostDrawer } from './PostDrawer.tsx';

const P = `${API}/planner/posts/p1`;
const open = (d: PostDetail | null, routes: Record<string, unknown> = {}, p: Planner = planner) => {
  const api = mockApi({ [`GET ${P}`]: d ?? { status: 500, body: { error: 'Post is away' } }, ...routes });
  const calls = { onClose: vi.fn(), onEdit: vi.fn(), onChanged: vi.fn() };
  renderPage(<PostDrawer id="p1" planner={p} {...calls} />, { definition, session: owner });
  return { api, ...calls };
};
const press = async (name: string) => {
  await waitFor(() => expect(screen.getByRole('button', { name })).toBeEnabled());
  await userEvent.click(screen.getByRole('button', { name }));
};
const confirmWith = async (name: string) => userEvent.click(within(await screen.findByRole('dialog', { name: /\?$/ })).getByRole('button', { name }));

describe('Post drawer', () => {
  it('says when the post cannot load', async () => {
    open(null);
    expect(await screen.findByText('Post is away')).toBeInTheDocument();
  });

  it('shows a draft with what it still needs, its approvals and tasks', async () => {
    open(detail({ text: null, labels: ['launch', 'plain'], network: 'x', scheduledAt: '2026-12-24T10:00:00Z', link: 'https://a.example' }, {
      problems: { text: 'Write the text for X' },
      approvals: [record({ status: 'pending' }, { id: 'a1' }), record({ status: 'rejected', reviewer: 'boss@acme.com', note: 'Too long' }, { id: 'a2' })],
      tasks: [record({ status: 'open', assignee: 'sam@acme.com' }, { id: 't1' }), record({ status: 'done', assignee: 'kim@acme.com', dueDate: '2026-12-24', note: 'Morning' }, { id: 't2' })],
    }));
    expect(await screen.findByText('Before it can go out: Write the text for X.')).toBeInTheDocument();
    for (const text of ['No text.', 'launch', 'Anyone who may approve', 'boss@acme.com: Too long', 'sam@acme.com', 'kim@acme.com, due 2026-12-24: Morning']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.getByText('11 characters, 0 hashtags.')).toBeInTheDocument();
    expect(screen.getByText('launch').querySelector('[data-color]')).toHaveAttribute('data-color', '#1565c0');
    expect(screen.getByText('plain').querySelector('[data-color]')).toBeNull();
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('asks before publishing and deleting', async () => {
    const { api, onClose, onChanged } = open(detail({}), { [`POST ${P}/do/publish`]: { post: {} }, [`POST ${P}/do/delete`]: { post: {} } });
    await press('Publish now');
    await confirmWith('Cancel');
    expect(api.to(`POST ${P}/do/publish`)).toHaveLength(0);
    await press('Publish now');
    await confirmWith('Publish now');
    expect(await screen.findByText('The post is on its way.')).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledTimes(1);
    await press('Delete');
    await confirmWith('Cancel');
    await press('Delete');
    await confirmWith('Delete');
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it('says why an action did not work', async () => {
    const { onChanged } = open(detail({ status: 'failed', error: 'The network said no' }), { [`POST ${P}/do/approval`]: { status: 409, body: { error: 'It waits already' } } });
    expect(await screen.findByText('The network said no')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    await press('Send for approval');
    expect(await screen.findByText('It waits already')).toBeInTheDocument();
    expect(onChanged).not.toHaveBeenCalled();
  });

  it('offers what each state allows', async () => {
    const { onEdit } = open(detail({ status: 'pending-approval' }), {}, { ...planner, manager: false, settings: { ...planner.settings, approvalRequired: true } });
    await press('Change');
    expect(onEdit).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: 'Back to draft' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Publish now' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'It is out already' })).toBeNull();
  });

  it('checks the quality and takes the better text', async () => {
    const report = { score: 55, points: [{ parameter: 'Clear', score: 5, reason: 'Long first line.' }], summary: 'Good start.', betterText: 'Open today!', low: true };
    let answer: unknown = { done: 0, failed: 1, results: [{ id: 'p1', ok: false, message: 'AI is off' }] };
    const { api, onEdit } = open(detail({}), { [`POST ${API}/planner/check`]: () => answer });
    await press('Check with AI');
    await dismiss('AI is off');
    answer = { done: 0, failed: 0, results: [] };
    await press('Check with AI');
    expect(await screen.findByText('The post could not be checked.')).toBeInTheDocument();
    answer = { done: 1, failed: 0, results: [{ id: 'p1', ok: true }] };
    api.set(`GET ${P}`, detail({}, { check: { report, by: 'asha@acme.com', at: '2026-12-20T10:00:00Z', stale: true } }));
    await press('Check with AI');
    expect(await screen.findByText('Good start. This is below the score you ask for.')).toBeInTheDocument();
    expect(screen.getByText('Clear: 5 of 10. Long first line.')).toBeInTheDocument();
    expect(screen.getByText(/The post changed since/)).toBeInTheDocument();
    await press('Use this text');
    expect(onEdit).toHaveBeenCalledWith(expect.objectContaining({ id: 'p1' }), 'Open today!');
  });

  it('shows a published post with its figures and explains them', async () => {
    const kept = { by: 'asha@acme.com', at: '2026-12-20T10:00:00Z', stale: false };
    const { api } = open(detail({ status: 'published', postUrl: 'https://x.example/1', publishedAt: '2026-12-15T12:30:00Z' }, {
      problems: { text: 'ignored' },
      facts: { comparedWith: 4, weekday: 2, hour: 18, characters: 40, hashtags: 2, figures: [{ key: 'likes', value: 12, average: 8 }, { key: 'views', value: 90, average: null }] },
      check: { ...kept, report: { score: 90, points: [], summary: 'Fine.', betterText: '', low: false } },
    }), { [`POST ${P}/analysis`]: {}, [`POST ${P}/do/copy`]: { post: {} }, [`GET ${P}/insights`]: { network: 'youtube', figures: [], notes: ['Not enough viewers yet.'] } });
    expect(await screen.findByText(/Out on a Tuesday around 18:00/)).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'Figures' })).getByText('—')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open it on the network' })).toHaveAttribute('href', 'https://x.example/1');
    expect(screen.queryByText(/Before it can go out/)).toBeNull();
    expect(screen.queryByText(/A better text/)).toBeNull();
    await press('Detailed insights');
    expect(await screen.findByText('Not enough viewers yet.')).toBeInTheDocument();
    api.set(`GET ${P}`, detail({ status: 'published' }, {
      check: { ...kept, report: { score: 90, points: [], summary: 'Fine.', betterText: 'Shorter', low: false } },
      analysis: { ...kept, report: { score: 80, summary: 'Above average.', worked: ['The picture'], improve: [], tryNext: ['A question'] } },
    }));
    await press('Explain with AI');
    expect(await screen.findByText('Above average.')).toBeInTheDocument();
    for (const text of ['The picture', 'A question']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.queryByText('What to change')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Use this text' })).toBeNull();
    await press('Delete');
    expect(await screen.findByText('It stays on the network; only this entry goes away.')).toBeInTheDocument();
    await confirmWith('Cancel');
    await press('Copy');
    expect(await screen.findByText('Copied as a new draft.')).toBeInTheDocument();
  });

  it('deletes a published post at its network, and says what the network answered', async () => {
    const out = { status: 'published', network: 'x', error: 'The post is out, its first comment is not: Not allowed', mediaUrl: 'https://cdn.example/a.jpg', mediaUrls: 'https://cdn.example/b.jpg', format: 'carousel', firstComment: 'Book now', altText: 'Our door', collaborators: ['ben', 'cafe.one'] };
    const { api, onChanged } = open(detail(out, { note: 'X takes no picture' }), { [`POST ${P}/do/take-down`]: { post: {} } });
    expect((await screen.findByText(out.error)).closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorWarning');
    for (const text of ['Carousel', 'Book now', 'Our door', '@ben, @cafe.one', 'Open picture or video 1', 'Open picture or video 2']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(screen.queryByText(/takes no picture/)).toBeNull();
    expect(screen.queryByRole('button', { name: 'Publish by hand' })).toBeNull();
    await press('Delete at the network');
    expect(await screen.findByRole('dialog', { name: 'Delete this post on X?' })).toBeInTheDocument();
    await confirmWith('Cancel');
    expect(api.to(`POST ${P}/do/take-down`)).toHaveLength(0);
    await press('Delete at the network');
    api.set(`GET ${P}`, detail({ ...out, status: 'removing', error: null }));
    await confirmWith('Delete at the network');
    expect(await screen.findByText('The network was asked to delete the post.')).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(await screen.findByRole('button', { name: 'Ask again to delete it' })).toBeInTheDocument();
    expect(screen.getByText(/The network is asked to delete it/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete' })).toBeNull();
  });

  it('offers nothing where the network cannot delete, and says before what it leaves out', async () => {
    const first = open(detail({ status: 'published', network: 'instagram' }));
    expect(await screen.findByRole('button', { name: 'Copy' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete at the network' })).toBeNull();
    expect(first.api.to(`GET ${P}`)).toHaveLength(1);
  });

  it('says before a post goes out what its network leaves out', async () => {
    open(detail({ network: 'x', mediaUrl: 'https://cdn.example/a.jpg' }, { note: 'X takes no picture or video from here: the post goes out without it' }));
    expect(await screen.findByText('X takes no picture or video from here: the post goes out without it.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the picture or video' })).toBeInTheDocument();
  });

  it('gives a task to publish by hand', async () => {
    const { api, onChanged } = open(detail({}), {
      [`GET ${API}/staff`]: { items: [{ email: 'sam@acme.com', name: 'Sam', role: 'member' }], total: 1 },
      [`POST ${P}/by-hand`]: { post: {}, task: {} },
    });
    await press('Publish by hand');
    const dialog = () => screen.getByRole('dialog', { name: 'Publish by hand' });
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Give the task' }));
    expect(await within(dialog()).findByText('Pick who publishes it')).toBeInTheDocument();
    await userEvent.click(within(dialog()).getByLabelText('Who publishes it'));
    await userEvent.click(await screen.findByRole('option', { name: /Sam/ }));
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Clear' }));
    await userEvent.click(within(dialog()).getByLabelText('Who publishes it'));
    await userEvent.click(await screen.findByRole('option', { name: /Sam/ }));
    await userEvent.type(within(dialog()).getByLabelText('Due day (optional)'), '2026-12-24');
    await userEvent.type(within(dialog()).getByLabelText('Note (optional)'), 'Morning');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Give the task' }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(api.to(`POST ${P}/by-hand`)[0]?.body).toEqual({ assignee: 'sam@acme.com', due: '2026-12-24', note: 'Morning' });
    await press('Publish by hand');
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Publish by hand' })).toBeNull());
  });

  it('marks a post as out with its link', async () => {
    const { api, onChanged } = open(detail({}), { [`POST ${P}/posted`]: { post: {} } });
    await press('It is out already');
    await press('Cancel');
    await press('It is out already');
    await press('Mark as published');
    expect(await screen.findByText('Paste the post\'s full https:// link')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Link of the post'), 'https://x.example/1');
    await press('Mark as published');
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(api.to(`POST ${P}/posted`)[0]?.body).toEqual({ url: 'https://x.example/1' });
  });

  it('closes', async () => {
    const { onClose } = open(detail({ title: null, network: 'x' }));
    await screen.findByText('We are open');
    await press('Close');
    expect(onClose).toHaveBeenCalled();
  });
});
