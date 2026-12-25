import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { API, definition, member } from './fixtures.ts';
import { Inbox, inView } from './Inbox.tsx';

const mine = record({ message: 'Mine', network: 'instagram', status: 'open', assignee: 'sam@acme.com' }, { id: 'i1' });
const other = record({ message: 'Rude words', network: 'x', status: 'open', assignee: 'ravi@acme.com', flagged: true, flagReason: 'Abuse' }, { id: 'i2' });
const nobody = record({ message: 'When do you open?', network: 'x', status: 'open', flagged: true }, { id: 'i3' });
const spam = record({ message: 'Buy followers', network: 'x', status: 'spam', flagged: true }, { id: 'i4' });
const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

describe('Inbox', () => {
  it('counts views over open items only', () => {
    const all = [mine, other, nobody, spam];
    const count = (v: Parameters<typeof inView>[1]) => all.filter((i) => inView(i, v, 'sam@acme.com')).length;
    expect([count('open'), count('flagged'), count('unassigned'), count('mine'), count('all')]).toEqual([3, 2, 1, 1, 4]);
  });

  it('says when a view is empty', async () => {
    mockApi({ [`GET ${API}/inbox/summary`]: { open: 0, flagged: 0, unassigned: 0, mine: 0 }, [`GET ${API}/m/inbox`]: page([]) });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    expect(await screen.findByText('Nothing here. New comments arrive with each sync.')).toBeInTheDocument();
  });

  it('switches views', async () => {
    mockApi({ [`GET ${API}/inbox/summary`]: { open: 3, flagged: 2, unassigned: 1, mine: 1 }, [`GET ${API}/m/inbox`]: page([mine, other, nobody]) });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    expect(await screen.findByText('Rude words')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Mine (1)' }));
    expect(screen.queryByText('Rude words')).not.toBeInTheDocument();
    expect(screen.getByText('Mine')).toBeInTheDocument();
  });

  it('keeps a reply within the network limit and sends it', async () => {
    const api = mockApi({ [`GET ${API}/inbox/summary`]: { open: 1, flagged: 1, unassigned: 1, mine: 0 }, [`GET ${API}/m/inbox`]: page([nobody]), [`POST ${API}/inbox/i3/reply`]: { item: nobody } });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'Reply' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send reply' }));
    expect(await within(dialog).findByText('Write the reply first.')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByLabelText('Your reply'));
    await userEvent.paste('a'.repeat(281));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send reply' }));
    expect(await within(dialog).findByText('A reply on X is at most 280 characters.')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Your reply'));
    await userEvent.type(within(dialog).getByLabelText('Your reply'), 'From 9 every day!');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Send reply' }));
    await screen.findByText('When do you open?');
    expect(api.to(`POST ${API}/inbox/i3/reply`)[0]?.body).toEqual({ text: 'From 9 every day!' });
  });

  it('says that an answer waits for a yes, and takes no second one', async () => {
    const asked = { ...nobody, values: { ...nobody.values, delivery: 'asking' } };
    mockApi({ [`GET ${API}/inbox/summary`]: { open: 1, flagged: 1, unassigned: 1, mine: 0 }, [`GET ${API}/m/inbox`]: page([asked]) });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    expect(await screen.findByText(/^An answer waits for the yes of an owner or admin/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Reply' })).toBeNull();
  });

  it('assigns an item to me', async () => {
    const api = mockApi({ [`GET ${API}/inbox/summary`]: { open: 1, flagged: 1, unassigned: 1, mine: 0 }, [`GET ${API}/m/inbox`]: page([nobody]), [`PUT ${API}/m/inbox/i3`]: nobody });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'Assign to me' }));
    expect(api.to(`PUT ${API}/m/inbox/i3`)[0]?.body).toMatchObject({ values: { assignee: 'sam@acme.com' }, version: 1 });
  });
});

describe('Several messages', () => {
  it('change together and are narrowed to one account', async () => {
    const named = record({ message: 'Hi', author: 'Asha', network: 'x', status: 'open' }, { id: 'i5' });
    const api = mockApi({
      [`GET ${API}/inbox/summary`]: { open: 2, flagged: 0, unassigned: 2, mine: 0 }, [`GET ${API}/m/inbox`]: page([nobody, named]),
      [`GET ${API}/m/channels`]: page([record({ name: 'Acme shop' }, { id: 'ch1' })]), [`POST ${API}/inbox/bulk`]: { status: 409, body: { error: 'Try again' } }, [`POST ${API}/inbox/read`]: { read: 2 },
    });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    const bar = within(await screen.findByRole('group', { name: 'Several at once' }));
    const all = () => bar.getByRole('checkbox');
    const change = async (name: string) => {
      await waitFor(() => expect(bar.getByLabelText('Change them')).not.toHaveAttribute('aria-disabled', 'true'));
      await userEvent.click(bar.getByLabelText('Change them'));
      await userEvent.click(await screen.findByRole('option', { name }));
    };
    const sent = () => api.to(`POST ${API}/inbox/bulk`).map((c) => c.body);
    expect(bar.queryByLabelText('Change them')).toBeNull();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick the message of Asha' }));
    expect(bar.getByText('1 picked')).toBeInTheDocument();
    await change('Assign to me');
    expect(await screen.findByText('Try again')).toBeInTheDocument();
    expect(bar.getByText('1 picked')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Pick the message of Asha' }));
    expect(bar.getByText('Pick all')).toBeInTheDocument();
    api.set(`POST ${API}/inbox/bulk`, { changed: 2 });
    const ids = ['i3', 'i5'];
    for (const [name, set] of [['Take the assignee off', { assignee: '' }], ['Mark done', { status: 'done' }], ['Open again', { status: 'open' }], ['Mark as spam', { status: 'spam' }], ['Flag', { flagged: true }], ['Take the flag off', { flagged: false }]] as const) {
      await userEvent.click(all());
      await change(name);
      await waitFor(() => expect(sent().at(-1)).toEqual({ ids, ...set }));
      await waitFor(() => expect(bar.getByText('Pick all')).toBeInTheDocument());
    }
    expect(sent()[0]).toEqual({ ids: ['i5'], assignee: 'sam@acme.com' });
    await userEvent.click(all());
    await userEvent.click(all());
    expect(bar.getByText('Pick all')).toBeInTheDocument();
    await userEvent.click(all());
    await userEvent.click(bar.getByRole('button', { name: 'Read with AI' }));
    await waitFor(() => expect(api.to(`POST ${API}/inbox/read`)[0]?.body).toEqual({ ids }));
    await waitFor(() => expect(bar.getByText('Pick all')).toBeInTheDocument());
    await userEvent.click(screen.getByLabelText('Account'));
    await userEvent.click(await screen.findByRole('option', { name: 'Acme shop' }));
    await waitFor(() => expect(api.to(`GET ${API}/m/inbox`).at(-1)?.query.get('f.account')).toBe('ch1'));
  }, 40_000);
});

describe('Inbox, more', () => {
  it('shows everything about an item and triages it, reporting a failure', async () => {
    const rich = record({
      message: 'Love it', author: 'Asha', network: 'mastodon', status: 'open', receivedAt: '2026-12-01T10:00:00Z', sentiment: 'positive',
      postText: 'Winter menu', reply: 'Thanks!', repliedBy: 'sam@acme.com',
    }, { id: 'i5' });
    const handle = record({ message: 'Hi', authorHandle: '@ravi', network: 'x', status: 'open', reply: 'Hello', sentiment: 'weird' }, { id: 'i6' });
    let fail = true;
    const api = mockApi({
      [`GET ${API}/inbox/summary`]: { status: 500, body: { error: 'No counts' } },
      [`GET ${API}/m/inbox`]: page([rich, handle]),
      [`PUT ${API}/m/inbox/i5`]: () => (fail ? { status: 409, body: { error: 'Changed by someone else' } } : rich),
    });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    expect(await screen.findByText('Asha')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Open' })).toBeInTheDocument();
    expect(screen.getByText('@ravi')).toBeInTheDocument();
    expect(screen.getByText('Positive')).toBeInTheDocument();
    expect(screen.getByText(/^mastodon · /)).toBeInTheDocument();
    expect(screen.getByText('On: Winter menu')).toBeInTheDocument();
    expect(screen.getByText('Replied by sam@acme.com: Thanks!')).toBeInTheDocument();
    expect(screen.getByText('Replied: Hello')).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Mark done' })[0]!);
    expect(await screen.findByText('Changed by someone else')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('Changed by someone else')).toBeNull();
    fail = false;
    await userEvent.click(screen.getAllByRole('button', { name: 'Spam' })[0]!);
    await waitFor(() => expect(api.to(`PUT ${API}/m/inbox/i5`).at(-1)?.body).toMatchObject({ values: { status: 'spam' } }));
    await waitFor(() => expect(api.to(`GET ${API}/m/inbox`).length).toBeGreaterThanOrEqual(2));
  });

  it('lists everything in All, including closed items without a reply button', async () => {
    const done = record({ message: 'Old', network: 'x', status: 'spam', assignee: 'sam@acme.com' }, { id: 'i7' });
    const api = mockApi({ [`GET ${API}/inbox/summary`]: { open: 0, flagged: 0, unassigned: 0, mine: 0 }, [`GET ${API}/m/inbox`]: page([done]) });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    expect(await screen.findByText('Nothing here. New comments arrive with each sync.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'All' }));
    expect(await screen.findByText('Old')).toBeInTheDocument();
    expect(screen.getByText('Someone')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Reply' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Assign to me' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Mark done' })).toBeNull();
    expect(api.to(`GET ${API}/m/inbox`).at(-1)?.query.get('f.status')).toBeNull();
  });

  it('shows an error loading the inbox, and nothing for an empty answer', async () => {
    let answer: unknown = { status: 500, body: { error: 'Inbox is down' } };
    mockApi({ [`GET ${API}/inbox/summary`]: null, [`GET ${API}/m/inbox`]: () => answer });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    expect(await screen.findByText('Inbox is down')).toBeInTheDocument();
    answer = null;
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(screen.queryByText('Inbox is down')).toBeNull());
    expect(screen.queryByText('Nothing here. New comments arrive with each sync.')).toBeNull();
  });

  it('counts a reply against the default limit on an unknown network and closes', async () => {
    const odd = record({ message: 'Hey', network: 'mastodon', status: 'open' }, { id: 'i8' });
    mockApi({ [`GET ${API}/inbox/summary`]: { open: 1, flagged: 0, unassigned: 1, mine: 0 }, [`GET ${API}/m/inbox`]: page([odd]) });
    renderPage(<Inbox title="Social inbox" />, { definition, session: member });
    await userEvent.click(await screen.findByRole('button', { name: 'Reply' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Your reply'), 'Hi');
    expect(within(dialog).getByText('2 / 2200')).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Yes, close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
