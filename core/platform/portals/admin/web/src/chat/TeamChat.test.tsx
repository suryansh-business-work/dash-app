import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import { call, CHAT, message, overview, stubMedia, tell, thread } from './fakes.ts';
import { TeamChat } from './TeamChat.tsx';

const PAGE = `GET ${CHAT}/threads/c-1/messages`;
const SEND = `POST ${CHAT}/threads/c-1/messages`;
const READ = `POST ${CHAT}/threads/c-1/read`;
const page = (messages = [message()], extra = {}) => ({ thread: thread(), messages, pinned: [], more: false, marks: [], ...extra });
const base = (over = {}) => ({
  [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [PAGE]: page(), [READ]: { read: true },
  [`POST ${CHAT}/threads/c-1/typing`]: { told: true }, ...over,
});
const show = () => renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
const toast = async (text: string) => {
  const said = (await screen.findByText(text)).closest<HTMLElement>('.MuiAlert-root')!;
  await userEvent.click(said.querySelector('button')!);
};
const more = async (line: ReturnType<typeof within>, name: string) => {
  await userEvent.click(line.getByRole('button', { name: 'More' }));
  await userEvent.click(await screen.findByRole('menuitem', { name }));
  await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
};
const openSales = async () => {
  await userEvent.click(await screen.findByRole('button', { name: /# sales/ }));
  return screen.findByRole('list', { name: 'Messages' });
};

beforeEach(() => { stubEventSource(); });

describe('TeamChat', () => {
  it('says while it loads and when it cannot', async () => {
    mockApi({ [`GET ${CHAT}`]: { status: 403, body: { error: 'Team chat is for the people of the organization.' } }, [`GET ${CHAT}/calls`]: { items: [], ice: [] } });
    show();
    expect(screen.getByText('Loading…')).toBeInTheDocument();
    expect(await screen.findByText('Team chat is for the people of the organization.')).toBeInTheDocument();
  });

  it('lists conversations and opens one, marking it read', async () => {
    const threads = [thread({ unread: 2 }), thread({ id: 'd-1', kind: 'direct', with: 'asha@acme.com', lastText: '', name: '' }), thread({ id: 'c-2', name: 'old', joined: false, lastText: '', archived: true })];
    const api = mockApi(base({ [`GET ${CHAT}`]: overview({ threads }) }));
    show();
    expect(await screen.findByLabelText('2 unread')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Available\s*Asha/ })).toHaveTextContent('No message yet');
    expect(screen.getByRole('button', { name: /# old \(archived\)/ })).toHaveTextContent('Not joined');
    expect(screen.getByText('Choose a conversation.')).toBeInTheDocument();
    const list = within(await openSales());
    expect(list.getByText('Hello')).toBeInTheDocument();
    expect(screen.getByText('Deals')).toBeInTheDocument();
    await waitFor(() => expect(api.to(READ)).toHaveLength(1));
  });

  it('says when a conversation is empty or there is none', async () => {
    mockApi(base({ [`GET ${CHAT}`]: overview({ threads: [] }) }));
    const { unmount } = show();
    expect(await screen.findByText(/No conversation yet/)).toBeInTheDocument();
    unmount();
    mockApi(base({ [PAGE]: page([]) }));
    show();
    await openSales();
    expect(await screen.findByText('No message yet. Say hello.')).toBeInTheDocument();
  });

  it('writes, answers and tells who is writing', async () => {
    const api = mockApi(base({ [SEND]: message({ id: 'm2', from: 'owner@acme.com' }) }));
    show();
    await openSales();
    const box = screen.getByRole('textbox', { name: /Message/ });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Write a message')).toBeInTheDocument();
    await userEvent.type(box, 'Hi');
    await waitFor(() => expect(api.to(`POST ${CHAT}/threads/c-1/typing`)).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }));
    expect(screen.getByText('Answering: Hello')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Reply' }));
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(SEND)[0]?.body).toEqual({ text: 'Hi', replyTo: 'm1', files: [] }));
    await userEvent.type(box, 'Again');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.to(SEND)[1]?.body).toEqual({ text: 'Again', replyTo: null, files: [] }));

    tell('admin.chat', { type: 'typing', thread: 'c-1', by: 'owner@acme.com' });
    expect(screen.queryByText(/is writing/)).not.toBeInTheDocument();
    tell('admin.chat', { type: 'typing', thread: 'c-1', by: 'asha@acme.com' });
    expect(await screen.findByText('Asha is writing…')).toBeInTheDocument();
    const before = api.to(PAGE).length;
    tell('admin.chat', { type: 'message', thread: 'c-1', message: message() });
    await waitFor(() => expect(screen.queryByText('Asha is writing…')).not.toBeInTheDocument());
    await waitFor(() => expect(api.to(PAGE).length).toBeGreaterThan(before));
    tell('admin.chat', { type: 'message', thread: 'other' });
  });

  it('reacts, pins, changes and takes back messages', async () => {
    const mine = message({ id: 'm2', from: 'owner@acme.com', text: 'Mine', editedAt: '2026-12-20T11:00:00Z', edits: 1, pinnedAt: '2026-12-20T11:00:00Z', mentions: ['owner@acme.com'],
      reactions: [{ by: 'asha@acme.com', emoji: '👍' }, { by: 'owner@acme.com', emoji: '🎉' }, { by: 'ravi@acme.com', emoji: '👍' }] });
    const gone = message({ id: 'm3', deletedAt: '2026-12-20T12:00:00Z', text: '' });
    const answer = message({ id: 'm4', replyTo: 'm3' });
    const answer2 = message({ id: 'm5', replyTo: 'm2' });
    const api = mockApi(base({
      [PAGE]: page([message(), mine, gone, answer, answer2], { pinned: [mine] }),
      [`POST ${CHAT}/messages/m1/reactions`]: message(), [`POST ${CHAT}/messages/m2/reactions`]: mine, [`POST ${CHAT}/messages/m1/pin`]: message(),
      [`PUT ${CHAT}/messages/m2`]: mine, [`GET ${CHAT}/messages/m2/edits`]: { edits: [{ text: 'Old words', at: '2026-12-20T10:30:00Z' }] },
      [`DELETE ${CHAT}/messages/m2`]: { status: 500, body: { error: 'Database down' } },
    }));
    show();
    await openSales();
    const first = within(screen.getAllByRole('listitem', { name: 'Message of Asha' })[0]!);
    expect(screen.getByText('This message was taken back.')).toBeInTheDocument();
    expect(screen.getByText('Asha: taken back')).toBeInTheDocument();
    expect(screen.getByText('Olga: Mine', { selector: 'span' })).toBeInTheDocument();
    expect(screen.getByText('Pinned')).toBeInTheDocument();

    await userEvent.click(first.getByRole('button', { name: 'React' }));
    await userEvent.click(within(screen.getByLabelText('Reactions')).getByRole('button', { name: '❤️' }));
    await waitFor(() => expect(api.to(`POST ${CHAT}/messages/m1/reactions`)[0]?.body).toEqual({ emoji: '❤️' }));
    await userEvent.click(screen.getByRole('button', { name: '👍 from Asha, ravi' }));
    await waitFor(() => expect(api.to(`POST ${CHAT}/messages/m2/reactions`)[0]?.body).toEqual({ emoji: '👍' }));
    await more(first, 'Pin');
    await waitFor(() => expect(api.to(`POST ${CHAT}/messages/m1/pin`)).toHaveLength(1));

    const own = within(screen.getAllByRole('listitem', { name: 'Message of Olga' })[0]!);
    await userEvent.click(own.getByRole('button', { name: 'More' }));
    expect(await screen.findByRole('menuitem', { name: 'Unpin' })).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    await userEvent.click(own.getByRole('button', { name: '(edited)' }));
    expect(await screen.findByText(/Old words/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await more(own, 'Edit');
    const edit = within(await screen.findByRole('dialog', { name: 'Change the message' }));
    await userEvent.clear(edit.getByRole('textbox', { name: /Message/ }));
    await userEvent.type(edit.getByRole('textbox', { name: /Message/ }), 'Better');
    await userEvent.click(edit.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${CHAT}/messages/m2`)[0]?.body).toEqual({ text: 'Better' }));

    await more(own, 'Take back');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Take this message back?' })).getByRole('button', { name: 'Cancel' }));
    expect(api.to(`DELETE ${CHAT}/messages/m2`)).toHaveLength(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await more(own, 'Take back');
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Take this message back?' })).getByRole('button', { name: 'Take back' }));
    await toast('Database down');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(`POST ${CHAT}/messages/m1/pin`, { status: 500, body: { error: 'No pin' } });
    await more(first, 'Pin');
    await toast('No pin');
  });

  it('pages back to earlier messages and forward again', async () => {
    const api = mockApi(base({ [PAGE]: page([message()], { more: true }) }));
    show();
    await openSales();
    await userEvent.click(screen.getByRole('button', { name: 'Earlier messages' }));
    await waitFor(() => expect(api.to(PAGE).at(-1)?.query.get('before')).toBe('2026-12-20T10:00:00Z'));
    await userEvent.click(await screen.findByRole('button', { name: 'Newest messages' }));
    await waitFor(() => expect(api.to(PAGE).at(-1)?.query.get('before')).toBeNull());
  });

  it('makes a channel, with errors under the fields', async () => {
    const made = thread({ id: 'c-9', name: 'ops' });
    const api = mockApi(base({ [`POST ${CHAT}/channels`]: made }));
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'New channel' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'New channel' }));
    await userEvent.type(dialog.getByRole('textbox', { name: /Name/ }), 'x');
    await userEvent.click(dialog.getByRole('button', { name: 'Make channel' }));
    expect(await dialog.findByText('Name the channel in 2 to 60 characters')).toBeInTheDocument();
    await userEvent.type(dialog.getByRole('textbox', { name: /Name/ }), 'ops');
    await userEvent.type(dialog.getByRole('textbox', { name: /Topic/ }), 'Keeping things up');
    await userEvent.click(dialog.getByRole('switch', { name: /Private/ }));
    await userEvent.click(dialog.getByRole('checkbox', { name: 'Asha' }));
    expect(dialog.queryByRole('checkbox', { name: 'Olga' })).not.toBeInTheDocument();
    await userEvent.click(dialog.getByRole('button', { name: 'Make channel' }));
    await toast('Channel made.');
    expect(api.to(`POST ${CHAT}/channels`)[0]?.body).toEqual({ name: 'xops', topic: 'Keeping things up', private: true, members: ['asha@acme.com'] });
  });

  it('changes, archives, joins and leaves a channel', async () => {
    const id = encodeURIComponent('c-1');
    const api = mockApi(base({
      [`PUT ${CHAT}/channels/${id}`]: thread({ name: 'deals' }), [`PUT ${CHAT}/channels/${id}/archive`]: thread({ archived: true }),
      [`POST ${CHAT}/channels/${id}/members`]: thread(),
    }));
    show();
    await openSales();
    await userEvent.click(screen.getByRole('button', { name: 'Settings' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Channel settings' }));
    expect(dialog.queryByRole('switch')).not.toBeInTheDocument();
    await userEvent.clear(dialog.getByRole('textbox', { name: /Name/ }));
    await userEvent.type(dialog.getByRole('textbox', { name: /Name/ }), 'deals');
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    await toast('Channel saved.');
    expect(api.to(`PUT ${CHAT}/channels/${id}`)[0]?.body).toEqual({ name: 'deals', topic: 'Deals' });
    await userEvent.click(screen.getByRole('button', { name: 'Archive' }));
    await waitFor(() => expect(api.to(`PUT ${CHAT}/channels/${id}/archive`)[0]?.body).toEqual({ archived: true }));
    await userEvent.click(screen.getByRole('button', { name: 'Leave' }));
    await waitFor(() => expect(api.to(`POST ${CHAT}/channels/${id}/members`)[0]?.body).toEqual({ action: 'leave' }));

    api.set(`GET ${CHAT}`, overview({ manages: false, threads: [thread({ joined: false, archived: true, createdBy: 'asha@acme.com' })] }));
    api.set(`POST ${CHAT}/channels/${id}/members`, { status: 500, body: { error: 'Cannot join' } });
    api.set(`PUT ${CHAT}/channels/${id}/archive`, { status: 500, body: { error: 'Cannot archive' } });
    tell('admin.chat', { type: 'thread', thread: 'c-1' });
    await userEvent.click(await screen.findByRole('button', { name: 'Join' }));
    await toast('Cannot join');
    expect(screen.getByText('This channel is archived.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Settings' })).not.toBeInTheDocument();

    api.set(`GET ${CHAT}`, overview({ threads: [thread({ archived: true })] }));
    tell('admin.chat', { type: 'thread', thread: 'c-1' });
    await userEvent.click(await screen.findByRole('button', { name: 'Bring back' }));
    await toast('Cannot archive');
  });

  it('opens a direct conversation and finds messages', async () => {
    const direct = thread({ id: 'd-1', kind: 'direct', with: 'ravi@acme.com', name: '' });
    const api = mockApi(base({
      [`POST ${CHAT}/direct`]: direct, [`GET ${CHAT}/threads/d-1/messages`]: page([], { thread: direct }),
      [`GET ${CHAT}/search`]: { items: [message({ text: 'Found it' })] },
    }));
    show();
    await screen.findByRole('button', { name: /# sales/ });
    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Message someone' }));
    expect(screen.getByRole('option', { name: 'Available Asha' })).toBeInTheDocument();
    api.set(`GET ${CHAT}`, overview({ threads: [thread(), direct] }));
    fireEvent.click(screen.getByRole('option', { name: 'Not here ravi' }));
    await waitFor(() => expect(api.to(`POST ${CHAT}/direct`)[0]?.body).toEqual({ email: 'ravi@acme.com' }));
    expect(await screen.findByText('No message yet. Say hello.')).toBeInTheDocument();

    await userEvent.type(screen.getByRole('textbox', { name: 'Search messages' }), 'fou');
    await userEvent.click(await screen.findByRole('button', { name: /Found it/ }));
    expect(screen.getByRole('textbox', { name: 'Search messages' })).toHaveValue('');
    expect(await screen.findByRole('list', { name: 'Messages' })).toBeInTheDocument();
    api.set(`GET ${CHAT}/search`, { items: [] });
    await userEvent.type(screen.getByRole('textbox', { name: 'Search messages' }), 'zz');
    expect(await screen.findByText('Nothing found.')).toBeInTheDocument();

    api.set(`POST ${CHAT}/direct`, { status: 422, body: { error: 'Cannot open', fields: {} } });
    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Message someone' }));
    fireEvent.click(screen.getByRole('option', { name: 'Not here ravi' }));
    await toast('Cannot open');
  });

  it('exports a conversation as a file, and says when it cannot', async () => {
    const files: Blob[] = [];
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (f: Blob) => { files.push(f); return 'blob:x'; }, revokeObjectURL: vi.fn() }));
    const api = mockApi(base({ [`GET ${CHAT}/threads/c-1/export`]: { name: '#sales', text: 'all of it' } }));
    show();
    await openSales();
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => expect(files).toHaveLength(1));
    api.set(`GET ${CHAT}/threads/c-1/export`, { name: '!!!', text: 'x' });
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => expect(files).toHaveLength(2));
    api.set(`GET ${CHAT}/threads/c-1/export`, { status: 500, body: { error: 'No export' } });
    await userEvent.click(screen.getByRole('button', { name: 'Export' }));
    await toast('No export');
  });

  it('calls the people of a conversation', async () => {
    stubMedia();
    const api = mockApi(base({ [`POST ${CHAT}/calls`]: call({ by: 'owner@acme.com', joined: ['owner@acme.com'] }) }));
    show();
    await openSales();
    await userEvent.click(screen.getByRole('button', { name: 'Video call' }));
    expect(await screen.findByRole('dialog', { name: 'Ringing…' })).toBeInTheDocument();
    expect(api.to(`POST ${CHAT}/calls`)[0]?.body).toEqual({ thread: 'c-1', video: true });
    tell('admin.call', { type: 'left', call: call({ status: 'ended' }) });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Call' }));
    await waitFor(() => expect(api.to(`POST ${CHAT}/calls`)[1]?.body).toEqual({ thread: 'c-1', video: false }));
  });
});
