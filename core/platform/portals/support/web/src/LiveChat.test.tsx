import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ChatDetail } from './api.ts';
import { agent, API, M, page, stubEvents, stubSound, stubUploads } from './fixtures.ts';
import { LiveChat } from './LiveChat.tsx';

const chat = record({ chatNo: 'CH-XYZ789', visitor: 'Neha', email: 'neha@example.com', status: 'waiting', lastMessage: 'Hello?', unread: 1 }, { id: 'h1' });
const answer = (values: Record<string, unknown> = {}, extra: Partial<ChatDetail> = {}): ChatDetail => ({
  chat: { ...chat, values: { ...chat.values, ...values } },
  messages: [record({ chat: 'h1', author: 'Neha', role: 'visitor', body: 'Hello?' }, { id: 'm1' })],
  ...extra,
});
const inbox = (path = '/o/acme') => renderPage(<LiveChat title="Live chat" />, { session: agent, path });

describe('Live chat', () => {
  it('lists waiting chats and asks to pick one', async () => {
    const api = mockApi({ [`GET ${M('chats')}`]: page([chat]) });
    inbox();
    expect(await screen.findByText('Neha')).toBeInTheDocument();
    expect(screen.getByText('Pick a chat to answer it.')).toBeInTheDocument();
    expect(api.calls[0]?.query.get('f.status')).toBe('waiting');
    await userEvent.click(screen.getByRole('tab', { name: 'Closed' }));
    expect(api.calls.at(-1)?.query.get('f.status')).toBe('closed');
  });

  it('opens a chat, marks it read and answers it', async () => {
    const api = mockApi({
      [`GET ${M('chats')}`]: page([chat]),
      [`GET ${API}/chats/h1`]: answer(),
      [`POST ${API}/chats/h1/read`]: answer({ unread: 0 }),
      [`POST ${API}/chats/h1/messages`]: answer({ status: 'active', agent: 'agent@acme.com', unread: 0 }, {
        messages: [
          record({ chat: 'h1', author: 'Neha', role: 'visitor', body: 'Hello?' }, { id: 'm1' }),
          record({ chat: 'h1', author: 'System', role: 'system', body: 'Support executive agent@acme.com will be assisting you now.' }, { id: 'm2' }),
          record({ chat: 'h1', author: 'agent@acme.com', authorEmail: 'agent@acme.com', role: 'agent', body: 'Hi Neha' }, { id: 'm3' }),
        ],
      }),
    });
    inbox('/o/acme?chat=h1');
    const messages = await screen.findByLabelText('Messages');
    expect(within(messages).getByText('Hello?')).toBeInTheDocument();
    expect(screen.getByText('Answering picks the chat up for you.')).toBeInTheDocument();
    await screen.findByText('neha@example.com');
    expect(api.to(`POST ${API}/chats/h1/read`)).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Message text or attachment required')).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Message'), 'Hi Neha');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Support executive agent@acme.com will be assisting you now.')).toBeInTheDocument();
    expect(screen.getByText(/^You ·/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/chats/h1/messages`)[0]?.body).toEqual({ body: 'Hi Neha', role: 'agent', attachments: [] });
  });

  it('lets anyone pick up a chat that only waits for a colleague', async () => {
    mockApi({
      [`GET ${M('chats')}`]: page([record({ visitor: 'Kiran', lastMessage: 'Hello?', status: 'waiting', agent: 'sam@acme.com' }, { id: 'h1' })]),
      [`GET ${API}/chats/h1`]: answer({ unread: 0, agent: 'sam@acme.com' }),
    });
    inbox('/o/acme?chat=h1');
    expect(await screen.findByText('Hello? · for sam@acme.com')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Pick up' })).toBeInTheDocument();
    expect(screen.getByText('Answering picks the chat up for you.')).toBeInTheDocument();
  });

  it('says when a quiet chat closes by itself', async () => {
    mockApi({ [`GET ${M('chats')}`]: page([]), [`GET ${API}/chats/h1`]: answer({ unread: 0 }, { closesAt: '2026-12-10T11:00:00Z' }) });
    inbox('/o/acme?chat=h1');
    expect(await screen.findByText(/^Closes by itself on .* when nobody writes\.$/)).toBeInTheDocument();
  });

  it('picks up, turns into a ticket and offers the transcript', async () => {
    const api = mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: answer({ unread: 0 }),
      [`POST ${API}/chats/h1/claim`]: answer({ unread: 0, status: 'active', agent: 'agent@acme.com' }),
      [`POST ${API}/chats/h1/ticket`]: answer({ unread: 0, status: 'active', agent: 'agent@acme.com', ticket: 't9' }, { ticket: record({ ticketNo: 'ST-T9T9T9' }, { id: 't9' }) }),
    });
    inbox('/o/acme?chat=h1');
    await userEvent.click(await screen.findByRole('button', { name: 'Transcript' }));
    const text = screen.getByRole('menuitem', { name: 'Text file' });
    expect(text).toHaveAttribute('href', `${API}/chats/h1/transcript?format=txt`);
    fireEvent.click(text);
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Pick up' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Pick up' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Make a ticket' }));
    expect(await screen.findByText('Followed up as a ticket (ST-T9T9T9).')).toBeInTheDocument();
    expect(api.to(`POST ${API}/chats/h1/claim`)).toHaveLength(1);
    expect(api.to(`POST ${API}/chats/h1/read`)).toHaveLength(0);
  });

  it('reopens a closed chat with a reason, and shows a refusal', async () => {
    const api = mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: answer({ unread: 0, status: 'closed', agent: 'agent@acme.com' }),
      [`POST ${API}/chats/h1/reopen`]: { status: 422, body: { error: 'This chat can no longer be reopened — the 3-day window has passed. Please start a new chat.' } },
    });
    inbox('/o/acme?chat=h1');
    await userEvent.click(await screen.findByRole('button', { name: 'Reopen' }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Reason'), 'Visitor called back');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Reopen' }));
    expect(await within(dialog).findByText(/3-day window has passed/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/chats/h1/reopen`)[0]?.body).toEqual({ reason: 'Visitor called back' });
  });

  it('shows a chat that failed to load', async () => {
    mockApi({ [`GET ${M('chats')}`]: page([]), [`GET ${API}/chats/h1`]: { status: 404, body: { error: 'Chat not found' } } });
    inbox('/o/acme?chat=h1');
    expect(await screen.findByText('Chat not found')).toBeInTheDocument();
  });

  it('opens a chat from the list, shows its agent, and closes it', async () => {
    const taken = record({ visitor: 'Kiran', status: 'active', agent: 'agent@acme.com', lastMessage: 'Thanks' }, { id: 'h2' });
    const api = mockApi({
      [`GET ${M('chats')}`]: page([taken]),
      [`GET ${API}/chats/h2`]: { chat: taken, messages: [record({ author: 'Kiran', role: 'visitor', body: '' }, { id: 'm1' }), record({ author: 'Sam', authorEmail: 'sam@acme.com', role: 'agent', body: 'On it' }, { id: 'm2' })] },
      [`POST ${API}/chats/h2/close`]: { chat: { ...taken, values: { ...taken.values, status: 'closed' } }, messages: [] },
    });
    inbox();
    expect(await screen.findByText('Thanks · agent@acme.com')).toBeInTheDocument();
    await userEvent.click(screen.getByText('Kiran'));
    const messages = await screen.findByLabelText('Messages');
    expect(screen.getByText('Chat · Kiran')).toBeInTheDocument();
    expect(within(messages).getByText('Attachment')).toBeInTheDocument();
    expect(within(messages).getByText(/^Sam ·/)).toBeInTheDocument();
    expect(screen.queryByText('Answering picks the chat up for you.')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pick up' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(await screen.findByText('No messages yet.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reopen' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/chats/h2/close`)).toHaveLength(1);
    expect(api.to(`GET ${M('chats')}`).length).toBeGreaterThan(1);
  });

  it('shows when the inbox cannot be loaded', async () => {
    mockApi({ [`GET ${M('chats')}`]: { status: 500, body: { error: 'Chats are down' } } });
    inbox();
    expect(await screen.findByText('Chats are down')).toBeInTheDocument();
  });

  it('keeps the chat when marking it read fails, and shows a refused action', async () => {
    const api = mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: answer({ ticket: 't9' }),
      [`POST ${API}/chats/h1/read`]: { status: 500 },
      [`POST ${API}/chats/h1/claim`]: { status: 409, body: { error: 'Someone else picked it up' } },
    });
    inbox('/o/acme?chat=h1');
    expect(await screen.findByText('Followed up as a ticket.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Make a ticket' })).not.toBeInTheDocument();
    await waitFor(() => expect(api.to(`POST ${API}/chats/h1/read`)).toHaveLength(1));
    await userEvent.click(screen.getByRole('button', { name: 'Pick up' }));
    expect(await screen.findByText('Someone else picked it up')).toBeInTheDocument();
  });

  it('keeps the message when sending fails', async () => {
    mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: answer({ unread: 0 }),
      [`POST ${API}/chats/h1/messages`]: { status: 503, body: { error: 'Chat is down' } },
    });
    inbox('/o/acme?chat=h1');
    fireEvent.change(await screen.findByLabelText('Message'), { target: { value: 'Hi Neha' } });
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByText('Chat is down')).toBeInTheDocument();
    expect(screen.getByLabelText('Message')).toHaveValue('Hi Neha');
  });

  it('reopens a closed chat, or leaves it on Cancel', async () => {
    const closed = answer({ unread: 0, status: 'closed', agent: 'agent@acme.com' });
    const api = mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: closed,
      [`POST ${API}/chats/h1/reopen`]: answer({ unread: 0, status: 'active', agent: 'agent@acme.com' }),
    });
    inbox('/o/acme?chat=h1');
    await userEvent.click(await screen.findByRole('button', { name: 'Reopen' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Reopen' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Reopen' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Close' })).toBeInTheDocument();
    expect(api.to(`POST ${API}/chats/h1/reopen`)[0]?.body).toEqual({ reason: '' });
  });

  it('searches the chats, and is heard when a visitor starts one', async () => {
    const send = stubEvents();
    const sound = stubSound();
    const api = mockApi({ [`GET ${M('chats')}`]: page([]) });
    inbox();
    await screen.findByText('No waiting chats.');
    fireEvent.change(screen.getByLabelText('Search chats'), { target: { value: 'neha' } });
    await waitFor(() => expect(api.calls.at(-1)?.query.get('q')).toBe('neha'));
    send('record', { module: 'chats', id: 'h1', action: 'updated' });
    send('record', { module: 'tickets', id: 't1', action: 'created' });
    expect(sound.count).toBe(0);
    api.set(`GET ${M('chats')}`, page([chat]));
    send('record', { module: 'chats', id: 'h1', action: 'created' });
    expect(await screen.findByText('Neha')).toBeInTheDocument();
    expect(sound.count).toBe(1);
  });

  it('shows a new message of the open chat, and leaves other chats alone', async () => {
    const send = stubEvents();
    const api = mockApi({ [`GET ${M('chats')}`]: page([]), [`GET ${API}/chats/h1`]: answer({ unread: 0 }) });
    inbox('/o/acme?chat=h1');
    await screen.findByText('Hello?');
    api.set(`GET ${API}/chats/h1`, answer({ unread: 0 }, { messages: [record({ author: 'Neha', role: 'visitor', body: 'Still there?' }, { id: 'm2' })] }));
    send('record', { module: 'chats', id: 'h2', action: 'updated' });
    send('record', { module: 'chat-messages', id: 'm2', action: 'created' });
    expect(await screen.findByText('Still there?')).toBeInTheDocument();
    expect(api.to(`GET ${API}/chats/h1`)).toHaveLength(2);
  });

  it('reads the chats again every minute when nothing is heard', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const api = mockApi({ [`GET ${M('chats')}`]: page([]) });
      inbox();
      await screen.findByText('No waiting chats.');
      await vi.advanceTimersByTimeAsync(60_000);
      await waitFor(() => expect(api.to(`GET ${M('chats')}`).length).toBeGreaterThan(1));
    } finally {
      vi.useRealTimers();
    }
  });

  it('sends a file without any text', async () => {
    const pdf = { id: 'f2', name: 'bill.pdf', mime: 'application/pdf', size: 5 };
    const sent = stubUploads(pdf);
    const api = mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: answer({ unread: 0 }),
      [`POST ${API}/chats/h1/messages`]: answer({ unread: 0 }, { messages: [record({ author: 'Sam', role: 'agent', body: '', attachments: [pdf] }, { id: 'm3' })] }),
    });
    inbox('/o/acme?chat=h1');
    fireEvent.change(await screen.findByLabelText('Upload Files'), { target: { files: [new File(['x'], 'bill.pdf', { type: 'application/pdf' })] } });
    await screen.findByText('bill.pdf');
    expect(sent[0]).toBe('/api/o/acme/files?module=chat-messages&field=attachments');
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByRole('link', { name: 'bill.pdf' })).toHaveAttribute('href', '/api/o/acme/files/f2');
    expect(api.to(`POST ${API}/chats/h1/messages`)[0]?.body).toEqual({ body: '', role: 'agent', attachments: [pdf] });
  });

  it('shows a visitor who is online, typing and has read the answer', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const send = stubEvents();
      const read = record({ chat: 'h1', author: 'agent@acme.com', role: 'agent', body: 'One moment' }, { id: 'm2', createdAt: '2026-12-10T10:00:00Z' });
      mockApi({
        [`GET ${M('chats')}`]: page([record({ visitor: 'Neha', status: 'waiting', withAi: true, lastMessage: 'Hello?' }, { id: 'h1' })]),
        [`GET ${API}/chats/h1`]: answer({ unread: 0, withAi: true, visitorReadAt: '2026-12-10T10:00:05Z' }, { messages: [read], presence: { online: true, typing: true } }),
      });
      inbox('/o/acme?chat=h1');
      expect(await screen.findByText('Online')).toBeInTheDocument();
      expect(screen.getByText('Neha is typing…')).toBeInTheDocument();
      expect(screen.getByText(/ · Read$/)).toBeInTheDocument();
      expect(screen.getByText(/^AI is answering this visitor/)).toBeInTheDocument();
      expect(screen.getByText('AI is answering · Hello?')).toBeInTheDocument();
      send('support.chat-typing', { chat: 'h1', typing: false });
      expect(screen.queryByText('Neha is typing…')).not.toBeInTheDocument();
      send('support.chat-typing', { chat: 'h2', typing: true });
      expect(screen.queryByText('Neha is typing…')).not.toBeInTheDocument();
      send('support.chat-typing', { chat: 'h1', typing: true });
      expect(screen.getByText('Neha is typing…')).toBeInTheDocument();
      await act(async () => { await vi.advanceTimersByTimeAsync(8100); });
      expect(screen.queryByText('Neha is typing…')).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('tells the visitor that the agent is typing, at most every few seconds', async () => {
    const TYPING = `POST ${API}/chats/h1/typing`;
    const api = mockApi({ [`GET ${M('chats')}`]: page([]), [`GET ${API}/chats/h1`]: answer({ unread: 0 }, { presence: { online: true, typing: false } }), [TYPING]: { status: 500, body: { error: 'Down' } } });
    inbox('/o/acme?chat=h1');
    const box = await screen.findByLabelText('Message');
    fireEvent.change(box, { target: { value: 'H' } });
    fireEvent.change(box, { target: { value: 'Hi' } });
    await waitFor(() => expect(api.to(TYPING)).toHaveLength(1));
    expect(screen.queryByText('Down')).not.toBeInTheDocument();
  });

  it('writes down who the visitor is', async () => {
    const NAME = `PUT ${API}/chats/h1/visitor`;
    const api = mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: answer({ unread: 0, visitor: 'Visitor', email: null }),
      [NAME]: answer({ unread: 0, visitor: 'Neha Rao', email: 'neha@example.com' }),
    });
    inbox('/o/acme?chat=h1');
    await userEvent.click(await screen.findByRole('button', { name: 'Visitor' }));
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'Visitor' }));
    const dialog = within(screen.getByRole('dialog', { name: 'Who is this visitor?' }));
    fireEvent.change(dialog.getByLabelText('Name'), { target: { value: '' } });
    fireEvent.change(dialog.getByLabelText('Email'), { target: { value: 'neha@example.com' } });
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect(await dialog.findByText("Enter the visitor's name")).toBeInTheDocument();
    fireEvent.change(dialog.getByLabelText('Name'), { target: { value: 'Neha Rao' } });
    await userEvent.click(dialog.getByRole('button', { name: 'Save' }));
    expect((await screen.findAllByText(/Neha Rao/)).length).toBeGreaterThan(0);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(NAME)[0]?.body).toEqual({ visitor: 'Neha Rao', email: 'neha@example.com', phone: '' });
  });

  it('passes a visitor with an email to CRM, once', async () => {
    const KEEP = `POST ${API}/chats/h1/customer`;
    const api = mockApi({
      [`GET ${M('chats')}`]: page([]),
      [`GET ${API}/chats/h1`]: answer({ unread: 0, email: 'neha@example.com' }),
      [KEEP]: answer({ unread: 0, email: 'neha@example.com', customerAt: '2026-12-24T10:00:00Z' }),
    });
    const first = inbox('/o/acme?chat=h1');
    await userEvent.click(await screen.findByRole('button', { name: 'Add to CRM' }));
    expect(await screen.findByText(/Sent to CRM as a customer/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add to CRM' })).not.toBeInTheDocument();
    expect(api.to(KEEP)).toHaveLength(1);
    first.unmount();
    api.set(`GET ${API}/chats/h1`, answer({ unread: 0, email: null, phone: null }));
    inbox('/o/acme?chat=h1');
    expect(await screen.findByRole('button', { name: 'Visitor' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add to CRM' })).not.toBeInTheDocument();
  });

  it('shows how the visitor rated the chat', async () => {
    const api = mockApi({ [`GET ${M('chats')}`]: page([]), [`GET ${API}/chats/h1`]: answer({ unread: 0, status: 'closed', rating: 2, feedback: 'Slow' }) });
    const first = inbox('/o/acme?chat=h1');
    expect(await screen.findByText('The visitor rated this chat 2/5: Slow.')).toBeInTheDocument();
    first.unmount();
    api.set(`GET ${API}/chats/h1`, answer({ unread: 0, status: 'closed', rating: 5 }));
    inbox('/o/acme?chat=h1');
    expect(await screen.findByText('The visitor rated this chat 5/5.')).toBeInTheDocument();
  });
});
