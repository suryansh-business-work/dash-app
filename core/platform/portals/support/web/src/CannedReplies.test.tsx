import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Canned } from './api.ts';
import { CannedReplies } from './CannedReplies.tsx';
import { agent, API, definition, M, page, ticketAnswer } from './fixtures.ts';
import { LiveChat } from './LiveChat.tsx';
import { Tickets } from './Tickets.tsx';

vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), RichTextEditor: (await import('./testkit.tsx')).PlainEditor }));

const LIST = `GET ${API}/canned-replies`;
const reply = (over: Partial<Canned> = {}): Canned => ({ id: 'c1', title: 'Refund sent', category: 'billing', body: 'Your money is on its way.\n\nIt takes <5 days\n& no more.', active: true, updatedAt: '2026-12-10T10:00:00Z', ...over });
const show = () => renderPage(<CannedReplies title="Canned replies" />, { definition, session: agent });

describe('Canned replies', () => {
  it('lists them, adds one and changes one', async () => {
    const api = mockApi({ [LIST]: { items: [reply(), reply({ id: 'c2', title: 'Hello', category: '', active: false })] }, [`POST ${API}/canned-replies`]: reply(), [`PUT ${API}/canned-replies/c1`]: reply() });
    show();
    expect(await screen.findByText('Billing')).toBeInTheDocument();
    expect(screen.getByText('Any')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'New reply' }));
    let dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('Give the reply a name')).toBeInTheDocument();
    expect(within(dialog).getByText('Write the reply')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Name'), 'Bye');
    await userEvent.type(within(dialog).getByLabelText('Reply'), 'Take care.');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`POST ${API}/canned-replies`)[0]?.body).toEqual({ title: 'Bye', category: '', body: 'Take care.', active: true });
    await userEvent.click(screen.getByText('Refund sent'));
    dialog = await screen.findByRole('dialog', { name: 'Edit reply' });
    await userEvent.click(within(dialog).getByLabelText('In use'));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${API}/canned-replies/c1`)[0]?.body).toMatchObject({ title: 'Refund sent', category: 'billing', active: false }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'New reply' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 20000);

  it('deletes one after a question, and says why it could not', async () => {
    const GONE = `DELETE ${API}/canned-replies/c1`;
    const api = mockApi({ [LIST]: { items: [reply()] }, [GONE]: { status: 404, body: { error: 'This canned reply is not here any more.' } } });
    show();
    const press = async (name: string) => {
      await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));
      await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await press('Cancel');
    expect(api.to(GONE)).toHaveLength(0);
    await press('Delete');
    expect(await screen.findByText('This canned reply is not here any more.')).toBeInTheDocument();
  });

  it('shows a failed load', async () => {
    mockApi({ [LIST]: { status: 500, body: { error: 'Database down' } } });
    show();
    expect(await screen.findByText('Database down')).toBeInTheDocument();
  });
});

describe('The picker', () => {
  it('adds a reply after what is typed on a ticket', async () => {
    const api = mockApi({ [`GET ${API}/tickets/t1`]: ticketAnswer(), [LIST]: { items: [reply()] } });
    renderPage(<Tickets title="Tickets" />, { definition, session: agent, path: '/o/acme?ticket=t1' });
    const pick = async () => {
      await userEvent.click(await screen.findByRole('button', { name: 'Canned replies' }));
      await userEvent.click(await screen.findByText('Refund sent'));
    };
    await pick();
    const words = '<p>Your money is on its way.</p><p>It takes &lt;5 days<br>&amp; no more.</p>';
    expect(screen.getByLabelText('Reply')).toHaveValue(words);
    expect(api.to(LIST)[0]?.query.get('offered')).toBe('true');
    await pick();
    expect(screen.getByLabelText('Reply')).toHaveValue(words + words);
  });

  it('adds a reply after what is typed in a chat, and says when there is none', async () => {
    const chat = record({ chatNo: 'CH-1', visitor: 'Neha', status: 'active', agent: 'agent@acme.com' }, { id: 'h1' });
    const api = mockApi({ [`GET ${M('chats')}`]: page([chat]), [`GET ${API}/chats/h1`]: { chat, messages: [] }, [LIST]: { items: [reply({ body: 'Bye.' })] } });
    renderPage(<LiveChat title="Live chat" />, { definition, session: agent, path: '/o/acme?chat=h1' });
    await userEvent.type(await screen.findByLabelText('Message'), 'Hi Neha');
    await userEvent.click(screen.getByRole('button', { name: 'Canned replies' }));
    await userEvent.click(await screen.findByText('Refund sent'));
    expect(screen.getByLabelText('Message')).toHaveValue('Hi Neha\n\nBye.');
    api.set(LIST, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Canned replies' }));
    expect(await screen.findByText(/No canned replies yet/)).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText('Search replies'), 'x');
    expect(await screen.findByText('No reply matches.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    api.set(LIST, { status: 500, body: { error: 'Database down' } });
    await userEvent.click(await screen.findByRole('button', { name: 'Canned replies' }));
    expect(await screen.findByText('Database down')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
  });
});
