import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { API, definition, member } from '../fixtures.ts';
import { Chats } from './Chats.tsx';
import { mapLink } from './ChatThread.tsx';
import { action, AT, chat, saved, SOCIAL, thread } from './fixtures.ts';

vi.setConfig({ testTimeout: 40_000 });
const C = `${API}/chats`;
const listed = (chats: unknown[], total = chats.length) => ({ chats, total, pageSize: 30 });
const show = (path = '/o/acme/chats') => renderPage(<Chats title="Direct messages" />, { definition, session: member, path });
const press = (name: string | RegExp) => userEvent.click(screen.getByRole('button', { name }));
const pick = async (label: string, option: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: label }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const some = [chat({ unread: 2, lead: 'hot', picture: 'https://cdn.x/a.png' }), chat({ id: 'c2', name: '', handle: 'ravi', lastText: '' }), chat({ id: 'c3', name: '', handle: '' })];

describe('The list of chats', () => {
  it('filters, searches, turns pages and marks all as read', async () => {
    const api = mockApi({ [`GET ${C}`]: listed(some, 70), [`POST ${C}/read-all`]: { read: 2 } });
    show();
    expect(await screen.findByText('Somebody')).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    expect(screen.getByText('Hot')).toBeInTheDocument();
    expect(screen.getByText(/^No words · /)).toBeInTheDocument();
    expect(screen.getByText('Pick a chat to read and answer it.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Go to page 2' }));
    await waitFor(() => expect(api.to(`GET ${C}`).at(-1)?.query.get('page')).toBe('2'));
    await pick('Show', 'Unread');
    await waitFor(() => expect(api.to(`GET ${C}`).at(-1)?.query.get('view')).toBe('unread'));
    expect(api.to(`GET ${C}`).at(-1)?.query.get('page')).toBe('1');
    await press('Mark all as read');
    expect(await screen.findByText('Every chat is marked as read.')).toBeInTheDocument();
    api.set(`GET ${C}`, listed([]));
    await userEvent.type(screen.getByRole('textbox', { name: 'Search name or message' }), 'zoe');
    expect(await screen.findByText(/^No chats here/)).toBeInTheDocument();
    expect(api.to(`GET ${C}`).at(-1)?.query.get('search')).toBe('zoe');
  });

  it('says why it could not load', async () => {
    const api = mockApi({ [`GET ${C}`]: { status: 500, body: { error: 'Chats are down' } } });
    show();
    expect(await screen.findByText('Chats are down')).toBeInTheDocument();
    api.set(`GET ${C}`, listed(some));
    await press('Try again');
    expect(await screen.findByText('ravi')).toBeInTheDocument();
  });
});

describe('One chat', () => {
  it('opens from the list, reads it, shows earlier messages and goes back', async () => {
    const first = { id: 'm1', text: 'Hi', files: [], out: false, at: AT - 1000, sender: '', auto: '' };
    const api = mockApi({
      [`GET ${C}`]: listed(some),
      [`GET ${C}/c1`]: ({ query }: { query: URLSearchParams }) => (query.get('before')
        ? thread({ messages: [first] })
        : thread({
          chat: chat({ unread: 1, lead: 'hot', leadReason: 'Wants a table for 20' }), more: true, pending: [action({ kind: 'message', state: 'failed', text: '', error: 'Not allowed' }), action({ id: 'a2', kind: 'message', state: 'sending', text: 'One moment' })],
          messages: [
            { id: 'm2', text: '', files: [{ kind: 'image', url: 'https://cdn.x/i.png' }, { kind: 'video', url: 'https://cdn.x/v' }, { kind: '', url: 'https://cdn.x/f' }], out: false, at: AT, sender: '', auto: '' },
            { id: 'm3', text: 'Welcome!', files: [], out: true, at: AT, sender: '', auto: 'rule' }, { id: 'm4', text: 'All well?', files: [], out: true, at: AT, sender: 'sam@acme.com', auto: '' },
          ],
        })),
      [`POST ${C}/c1`]: chat(),
    });
    show();
    await userEvent.click(await screen.findByText('Asha'));
    expect(await screen.findByRole('region', { name: 'Chat with Asha' })).toBeInTheDocument();
    expect(screen.getByText('@asha · Instagram · Acme Café')).toBeInTheDocument();
    expect(screen.getByText('Wants a table for 20')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Picture in the chat' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the video' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the file' })).toBeInTheDocument();
    expect(screen.getByText(/^You · sent by itself · /)).toBeInTheDocument();
    expect(screen.getByText(/^You · sam@acme.com · /)).toBeInTheDocument();
    expect(screen.getByText('Not sent: Not allowed')).toBeInTheDocument();
    expect(screen.getByText('Being sent')).toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${C}/c1`)[0]?.body).toEqual({ read: true }));
    await press('Show earlier messages');
    expect(await screen.findByText('Hi')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Show earlier messages' })).toBeNull();
    await userEvent.click(screen.getByText('All chats'));
    expect(await screen.findByText('Pick a chat to read and answer it.')).toBeInTheDocument();
  });

  it('changes whose it is, the lead, the state and the automatic messages', async () => {
    let now = chat({ unread: 1, handle: '', assignee: 'sam@acme.com' });
    const api = mockApi({
      [`GET ${C}`]: listed(some), [`GET ${C}/c1`]: () => thread({ chat: now, account: null }),
      [`GET ${API}/staff`]: { items: [{ email: 'sam@acme.com', name: 'Sam', role: 'member' }], total: 1 },
      // Reading it cannot be written down: the chat stays usable.
      [`POST ${C}/c1`]: ({ body }: { body: object }) => ('read' in body ? { status: 500, body: { error: 'No' } } : now),
    });
    show('/o/acme/chats?chat=c1');
    await screen.findByRole('region', { name: 'Chat with Asha' });
    // While one change is on its way, the next has to wait.
    const flip = async () => {
      const it = screen.getByRole('switch', { name: 'No automatic messages to this person' });
      await waitFor(() => expect(it).toBeEnabled());
      await userEvent.click(it);
    };
    const sent = () => api.to(`POST ${C}/c1`).map((c) => c.body);
    await pick('Lead', 'Warm');
    expect(await screen.findByText('Lead saved.')).toBeInTheDocument();
    now = chat({ status: 'done', stopped: true });
    await press('Mark done');
    expect(await screen.findByText('Chat marked as done.')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'Open again' }));
    expect(await screen.findByText('Chat opened again.')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'No automatic messages to this person' })).toBeChecked();
    now = chat({ assignee: 'sam@acme.com' });
    await flip();
    expect(await screen.findByText('Automatic messages are allowed again.')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('switch', { name: 'No automatic messages to this person' })).not.toBeChecked());
    await flip();
    expect(await screen.findByText('This person gets no automatic messages.')).toBeInTheDocument();
    const who = screen.getByRole('combobox', { name: 'Who takes care of it' });
    await waitFor(() => expect(who).toHaveValue('Sam'));
    now = chat();
    await userEvent.clear(who);
    expect(await screen.findByText('Nobody has this chat now.')).toBeInTheDocument();
    await waitFor(() => expect(who).toHaveValue(''));
    await userEvent.click(who);
    await userEvent.click(await screen.findByRole('option', { name: /Sam/ }));
    expect(await screen.findByText('Chat given to them.')).toBeInTheDocument();
    expect(sent()).toEqual(expect.arrayContaining([{ lead: 'warm' }, { status: 'done' }, { status: 'open' }, { stopped: false }, { stopped: true }, { assignee: '' }, { assignee: 'sam@acme.com' }]));
  });

  it('pauses AI in one chat and lets it go on', async () => {
    let now = chat();
    const api = mockApi({ [`GET ${C}`]: listed(some), [`GET ${C}/c1`]: () => thread({ chat: now }), [`POST ${C}/c1`]: () => now });
    show('/o/acme/chats?chat=c1');
    await screen.findByRole('button', { name: 'Pause AI in this chat' });
    now = chat({ paused: 'Left to people: A complaint' });
    await press('Pause AI in this chat');
    expect(await screen.findByText('AI is paused in this chat. Left to people: A complaint')).toBeInTheDocument();
    now = chat();
    await press('Let AI answer again');
    expect(await screen.findByText('AI may answer here again.')).toBeInTheDocument();
    expect(api.to(`POST ${C}/c1`).map((c) => c.body)).toEqual([{ ai: false }, { ai: true }]);
  });

  it('writes an answer with help: a suggestion, a saved reply, a place and a picture', async () => {
    const api = mockApi({
      [`GET ${C}`]: listed(some), [`GET ${C}/c1`]: thread({ limit: 60 }), [`GET ${SOCIAL}/replies`]: { replies: [] },
      [`GET ${API}/m/media`]: { items: [record({ name: 'Shop', file: { id: 'f1', mime: 'image/png' } }, { id: 'm1' })], total: 1, page: 1, pageSize: 100 }, [`POST ${API}/media/m1/address`]: { url: 'https://cdn.x/a.png' },
      [`POST ${C}/c1/draft`]: { replies: ['We open at 9.', 'Come by!'], lead: 'hot', reason: '' }, [`POST ${C}/c1/send`]: action(),
    });
    show('/o/acme/chats?chat=c1');
    const box = await screen.findByRole('textbox', { name: 'Your message' });
    await press('Send');
    expect(await screen.findByText('Write the message first.')).toBeInTheDocument();
    await pick('Suggest in', 'Hinglish');
    await press('Suggest replies');
    await waitFor(() => expect(api.to(`POST ${C}/c1/draft`)[0]?.body).toEqual({ hint: '', language: 'Hinglish' }));
    const group = await screen.findByRole('group', { name: 'Suggested replies' });
    await userEvent.click(within(group).getByRole('button', { name: 'Come by!' }));
    expect(box).toHaveValue('Come by!');
    await press('Add a location');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Add a location');
    await userEvent.type(screen.getByRole('textbox', { name: 'Name or address' }), '1 A');
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(box).toHaveValue(`Come by!\n${mapLink('1 A')}`));
    await press('Send');
    expect(await screen.findByText('Use at most 60 characters.')).toBeInTheDocument();
    await userEvent.clear(box);
    await userEvent.click(box);
    await userEvent.paste('Hi {first_name}, {discount}!');
    expect(await screen.findByText('Nothing fills in {discount}: write it out')).toBeInTheDocument();
    await userEvent.clear(box);
    await userEvent.type(box, 'See you');
    await press('Pick from the media library');
    await userEvent.click(await screen.findByRole('button', { name: 'Use' }));
    await waitFor(() => expect(screen.getByLabelText('Picture (web address)')).toHaveValue('https://cdn.x/a.png'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Send');
    await waitFor(() => expect(api.to(`POST ${C}/c1/send`)[0]?.body).toEqual({ text: 'See you', picture: 'https://cdn.x/a.png', track: false }));
    await waitFor(() => expect(box).toHaveValue(''));
    expect(screen.queryByRole('group', { name: 'Suggested replies' })).toBeNull();
    await press('Saved replies');
    expect(await screen.findByText('No saved replies yet')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
  });

  it('fills in a saved reply and decides on an automatic answer', async () => {
    const api = mockApi({
      [`GET ${C}`]: listed(some), [`GET ${C}/c1`]: thread({ window: 'late', pending: [action({ kind: 'message', text: 'See our list' }), action({ id: 'a7', kind: 'message', state: 'asking', text: 'At 8?' }), action({ id: 'a8', kind: 'message', state: 'rejected', text: 'At 9?', error: 'Not approved: we close' }), action({ id: 'a2', kind: 'message', state: 'scheduled', text: 'Later' })] }),
      [`GET ${SOCIAL}/replies`]: { replies: [saved({ picture: 'https://cdn.x/h.png' })] }, [`POST ${SOCIAL}/actions/a1/decide`]: action(), [`POST ${SOCIAL}/actions/a2/decide`]: action(),
    });
    show('/o/acme/chats?chat=c1');
    expect(await screen.findByText(/^More than 24 hours have passed/)).toBeInTheDocument();
    await press('Saved replies');
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Hours' }));
    expect(screen.getByRole('textbox', { name: 'Your message', hidden: true })).toHaveValue('We open at 9.');
    expect(screen.getByRole('textbox', { name: 'Picture (web address)', hidden: true })).toHaveValue('https://cdn.x/h.png');
    await userEvent.click((await screen.findAllByRole('button', { name: 'Send now' }))[0]!);
    expect(await screen.findByText('Sent on its way.')).toBeInTheDocument();
    await userEvent.click(screen.getAllByRole('button', { name: 'Drop' })[1]!);
    expect(await screen.findByText('Dropped.')).toBeInTheDocument();
    expect(api.to(`POST ${SOCIAL}/actions/a1/decide`)[0]?.body).toEqual({ yes: true });
    expect(api.to(`POST ${SOCIAL}/actions/a2/decide`)[0]?.body).toEqual({ yes: false });
  });

  it('puts an emoji where the cursor is, and sends an uploaded picture', async () => {
    class FakeXhr {
      status = 200;
      responseText = JSON.stringify({ id: 'f9', name: 'cup.png', mime: 'image/png', size: 1 });
      upload = {};
      onload = () => {};
      open() {}
      setRequestHeader() {}
      send() { setTimeout(() => this.onload(), 0); }
    }
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const api = mockApi({
      [`GET ${C}`]: listed(some), [`GET ${C}/c1`]: thread({}), [`GET ${SOCIAL}/replies`]: { replies: [] },
      [`POST ${API}/m/media`]: record({ name: 'cup.png' }, { id: 'm9' }), [`POST ${API}/media/m9/address`]: { url: 'https://cdn.x/cup.png' }, [`POST ${C}/c1/send`]: action(),
    });
    show('/o/acme/chats?chat=c1');
    const box = await screen.findByRole<HTMLTextAreaElement>('textbox', { name: 'Your message' });
    await userEvent.type(box, 'Hi there');
    box.setSelectionRange(2, 2);
    await press('Add an emoji');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Emoji' })).getByRole('button', { name: 'Wave' }));
    expect(box).toHaveValue('Hi👋 there');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Add an emoji');
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getByRole('button', { name: 'Upload a picture' }));
    fireEvent.change(screen.getByTestId('picture-upload'), { target: { files: [] } });
    await userEvent.upload(screen.getByTestId('picture-upload'), new File(['x'], 'cup.png', { type: 'image/png' }));
    await waitFor(() => expect(screen.getByLabelText('Picture (web address)')).toHaveValue('https://cdn.x/cup.png'));
    await press('Send');
    await waitFor(() => expect(api.to(`POST ${C}/c1/send`)[0]?.body).toEqual({ text: 'Hi👋 there', picture: 'https://cdn.x/cup.png', track: false }));
    vi.unstubAllGlobals();
  });

  it('cannot answer when the time is over or the account cannot send, and says why it did not load', async () => {
    const api = mockApi({ [`GET ${C}`]: listed(some), [`GET ${C}/c1`]: { status: 404, body: { error: 'No such chat' } }, [`GET ${C}/c2`]: thread({ window: 'closed', messages: [] }), [`GET ${C}/c3`]: thread({ ready: false }) });
    show('/o/acme/chats?chat=c1');
    expect(await screen.findByText('No such chat')).toBeInTheDocument();
    expect(api.to(`POST ${C}/c1`)).toEqual([]);
    await userEvent.click(screen.getByText('ravi'));
    expect(await screen.findByText(/^The network takes an answer only within 24 hours/)).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: 'Your message' })).toBeNull();
    await userEvent.click(screen.getByText('Somebody'));
    expect(await screen.findByText(/^This account cannot send direct messages now/)).toBeInTheDocument();
  });
});

describe('The overview', () => {
  const all = { open: 12, unread: 1, unreadMessages: 4, waiting: 3, hot: 2, mine: 1 };
  it('shows how the chats do and opens the one that waits longest', async () => {
    mockApi({
      [`GET ${C}/overview`]: { all, accounts: [{ ...all, connection: 'k1', network: 'instagram', name: 'Acme Café', ready: true }, { ...all, connection: 'k2', network: 'facebook', name: 'Acme', ready: false }], replyMinutes: 12.4, replies: 1, longest: [chat(), chat({ id: 'c2', name: 'Ravi', lastText: '' })] },
      [`GET ${C}`]: listed(some), [`GET ${C}/c1`]: thread(),
    });
    show('/o/acme/chats?selectedtab=overview');
    expect(await screen.findByText('12 minutes')).toBeInTheDocument();
    expect(screen.getByText('In 1 chat')).toBeInTheDocument();
    expect(screen.getByText(/^No words · since /)).toBeInTheDocument();
    expect(screen.getByText('Cannot send now')).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    await userEvent.click(screen.getByRole('link', { name: 'Open the chat with Asha' }));
    expect(await screen.findByRole('region', { name: 'Chat with Asha' })).toBeInTheDocument();
  });

  it('copes with nothing yet, long waits and a failure', async () => {
    const api = mockApi({ [`GET ${C}/overview`]: { status: 500, body: { error: 'No figures' } } });
    const { unmount } = show('/o/acme/chats?selectedtab=overview');
    expect(await screen.findByText('No figures')).toBeInTheDocument();
    api.set(`GET ${C}/overview`, { all, accounts: [], replyMinutes: null, replies: 0, longest: [] });
    await press('Try again');
    expect(await screen.findByText('Nobody waits for an answer.')).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
    expect(screen.getByText(/^No account sends and gets direct messages yet/)).toBeInTheDocument();
    unmount();
    api.set(`GET ${C}/overview`, { all, accounts: [], replyMinutes: 180, replies: 9, longest: [] });
    show('/o/acme/chats?selectedtab=overview');
    expect(await screen.findByText('3 hours')).toBeInTheDocument();
  });
});

describe('Saved replies', () => {
  it('adds, changes and removes them', async () => {
    const R = `${SOCIAL}/replies`;
    const api = mockApi({ [`GET ${R}`]: { status: 500, body: { error: 'No replies' } }, [`POST ${R}`]: saved(), [`DELETE ${R}/s1`]: {} });
    show('/o/acme/chats?selectedtab=replies');
    expect(await screen.findByText('No replies')).toBeInTheDocument();
    api.set(`GET ${R}`, { replies: [] });
    await press('Try again');
    expect(await screen.findByText(/^No saved replies yet/)).toBeInTheDocument();
    await press('Add a reply');
    await press('Save');
    expect(await screen.findByText('Give it a name')).toBeInTheDocument();
    expect(screen.getByText('Write the answer')).toBeInTheDocument();
    await userEvent.type(screen.getByRole('textbox', { name: /^Name/ }), 'Hours');
    await userEvent.type(screen.getByRole('textbox', { name: /^Answer/ }), 'We open at 9.');
    api.set(`GET ${R}`, { replies: [saved({ picture: 'https://cdn.x/h.png' })] });
    await press('Save');
    expect(await screen.findByText(/With a picture/)).toBeInTheDocument();
    expect(api.to(`POST ${R}`)[0]?.body).toEqual({ data: { title: 'Hours', text: 'We open at 9.', picture: '' } });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Change Hours');
    await press('Take it off');
    await press('Save');
    await waitFor(() => expect(api.to(`POST ${R}`)[1]?.body).toEqual({ id: 's1', rev: 1, data: { title: 'Hours', text: 'We open at 9.', picture: '' } }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Add a reply');
    await press('Cancel');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Remove Hours');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${R}/s1`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await press('Remove Hours');
    await userEvent.click(await screen.findByRole('button', { name: 'Remove' }));
    expect(await screen.findByText('Reply removed.')).toBeInTheDocument();
  });
});
