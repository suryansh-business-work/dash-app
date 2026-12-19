import { formatDate } from '@dashapp/platform-ui';
import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, member } from './fixtures.ts';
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

  it('says when nothing waits, and has every task under its own tab', async () => {
    mockApi({ [`GET ${API}/m/tasks`]: page([]) });
    show();
    expect(await screen.findByText(/Nothing waits for you/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Tasks' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'All tasks' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'All tasks' })).toBeInTheDocument();
  });
});
