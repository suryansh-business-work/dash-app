import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import { choose } from './planner/fixtures.ts';
import { Tasks } from './Tasks.tsx';

const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const task = (id: string, title: string, more: object = {}) => record({ title, kind: 'todo', status: 'open', assignee: 'sam@acme.com', ...more }, { id });
const show = () => renderPage(<Tasks title="Tasks" />, { definition, session: member });

describe('Tasks', () => {
  it('shows what waits for me, with the post it is about, and closes one', async () => {
    const api = mockApi({
      [`GET ${API}/m/tasks`]: page([
        task('t1', 'Publish Offer by hand', { assignee: 'Sam@Acme.com', dueDate: '2020-01-05', body: 'Use the new picture', post: 'p1', link: 'https://cdn.example/a.jpg' }), task('t2', 'Call Asha', { dueDate: '2999-01-05' }),
        task('t3', 'Not mine', { assignee: 'amy@acme.com', body: 'Ask sam@acme.com' }),
      ]),
      [`POST ${API}/tasks/t1/complete`]: { task: {} },
    });
    show();
    expect(await screen.findByText(`Was due ${formatDate('2020-01-05')}`)).toBeInTheDocument();
    expect(screen.getByText(`Due ${formatDate('2999-01-05')}`)).toBeInTheDocument();
    expect(screen.queryByText('Not mine')).toBeNull();
    expect(api.to(`GET ${API}/m/tasks`)[0]?.query.get('q')).toBe('sam@acme.com');
    expect(screen.getByRole('link', { name: 'Open the post of Publish Offer by hand' })).toHaveAttribute('href', '/o/acme/posts?post=p1');
    expect(screen.getByRole('link', { name: 'Open link' })).toHaveAttribute('href', 'https://cdn.example/a.jpg');
    await userEvent.click(screen.getAllByRole('button', { name: 'Mark done' })[0]!);
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Mark it done' })).getByRole('button', { name: 'Done' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${API}/tasks/t1/complete`)[0]?.body).toEqual({ note: '' });
  });

  it('closes several at once and says which could not', async () => {
    const api = mockApi({
      [`GET ${API}/m/tasks`]: page([task('t1', 'One'), task('t2', 'Two')]),
      [`POST ${API}/tasks/t1/complete`]: { task: {} }, [`POST ${API}/tasks/t2/complete`]: { status: 409, body: { error: 'This task is already closed.' } },
    });
    show();
    const both = async () => {
      await userEvent.click(await screen.findByRole('checkbox', { name: 'One' }));
      await userEvent.click(screen.getByRole('checkbox', { name: 'Two' }));
      await userEvent.click(screen.getByRole('button', { name: 'Mark 2 done' }));
      const dialog = screen.getByRole('dialog', { name: 'Mark 2 tasks done' });
      await userEvent.type(within(dialog).getByLabelText('Note (optional)'), 'All posted');
      await userEvent.click(within(dialog).getByRole('button', { name: 'Done' }));
    };
    await both();
    expect(await screen.findByText('1 done, 1 could not be closed.')).toBeInTheDocument();
    expect(api.to(`POST ${API}/tasks/t1/complete`)[0]?.body).toEqual({ note: 'All posted' });
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    api.set(`POST ${API}/tasks/t2/complete`, { task: {} });
    await both();
    expect(await screen.findByText('2 done.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('checkbox', { name: 'One' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'One' }));
    expect(screen.queryByRole('button', { name: /^Mark \d/ })).toBeNull();
  }, 20_000);

  it('skips one, unless a sequence waits for it', async () => {
    const api = mockApi({
      [`GET ${API}/m/tasks`]: page([record({ title: 'Highlight', kind: 'social', status: 'open', assignee: 'sam@acme.com', channel: 'ch1' }, { id: 't1', refs: { channel: { id: 'ch1', title: 'Acme shop', deleted: false } } }), task('t2', 'Write to Asha', { kind: 'dm', enrollment: 'e1' })]),
      [`POST ${API}/tasks/t1/complete`]: { task: {} },
    });
    show();
    expect(await screen.findByText('On Acme shop')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Skip Write to Asha' })).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Skip Highlight' }));
    const dialog = screen.getByRole('dialog', { name: 'Skip it' });
    await userEvent.type(within(dialog).getByLabelText('Note (optional)'), 'Too old');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Skip' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(api.to(`POST ${API}/tasks/t1/complete`)[0]?.body).toEqual({ note: 'Too old', skipped: true });
  });

  it('adds work to do in the app of a network, with its steps', async () => {
    const api = mockApi({ [`GET ${API}/m/tasks`]: page([]), [`GET ${API}/m/channels`]: page([record({ name: 'Acme shop' }, { id: 'ch1' })]), [`GET ${API}/staff`]: { items: [] }, [`POST ${API}/m/tasks`]: record({}) });
    show();
    const open = async () => {
      await userEvent.click(await screen.findByRole('button', { name: 'New social to-do' }));
      return screen.findByRole('dialog', { name: 'New social to-do' });
    };
    let dialog = await open();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    dialog = await open();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add it' }));
    expect(await screen.findByText('The to-do was added.')).toBeInTheDocument();
    const sent = () => (api.to(`POST ${API}/m/tasks`).at(-1)!.body as { values: Record<string, unknown> }).values;
    expect(sent()).toMatchObject({ title: 'Add a story to a highlight', kind: 'social', status: 'open', assignee: 'sam@acme.com', link: null, channel: null, dueDate: null });
    expect(sent().body).toContain('Press Highlight');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    dialog = await open();
    await choose('What it is', 'Pin a post to the profile', dialog);
    expect(within(dialog).getByLabelText('Title')).toHaveValue('Pin a post to the profile');
    await choose('What it is', 'Something else', dialog);
    expect(within(dialog).getByLabelText('Title')).toHaveValue('');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add it' }));
    expect(await within(dialog).findByText('Say what is to do')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Title'), 'Reply to the poll');
    await userEvent.type(within(dialog).getByLabelText('Link (optional)'), 'https://i.g/1');
    await userEvent.type(within(dialog).getByLabelText('Due day (optional)'), '2027-01-05');
    await choose('Account', 'Acme shop', dialog);
    await userEvent.click(within(dialog).getByRole('button', { name: 'Add it' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(sent()).toMatchObject({ title: 'Reply to the poll', body: null, link: 'https://i.g/1', channel: 'ch1', dueDate: '2027-01-05' });
  }, 30_000);

  it('says when nothing waits, and has every task under its own tab', async () => {
    mockApi({ [`GET ${API}/m/tasks`]: page([]) });
    show();
    expect(await screen.findByText(/Nothing waits for you/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Tasks' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'All tasks' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'All tasks' })).toBeInTheDocument();
  });
});
