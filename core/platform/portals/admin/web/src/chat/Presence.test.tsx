import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import { CHAT, overview, tell, thread } from './fakes.ts';
import { TeamChat } from './TeamChat.tsx';

const STATUS = `PUT ${CHAT}/status`;
const direct = (id: string, email: string) => thread({ id, kind: 'direct', name: '', topic: '', with: email, members: ['owner@acme.com', email] });
const base = {
  [`GET ${CHAT}`]: overview({ threads: [direct('d-1', 'asha@acme.com'), direct('d-2', 'left@acme.com')] }),
  [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [`POST ${CHAT}/threads/d-1/read`]: { read: true }, [`POST ${CHAT}/received`]: { conversations: 0 },
  [`GET ${CHAT}/threads/d-1/messages`]: { thread: direct('d-1', 'asha@acme.com'), messages: [], pinned: [], more: false, marks: [] },
};
const show = () => renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
const choose = async (name: RegExp) => {
  await userEvent.click(await screen.findByRole('combobox', { name: /My status/ }));
  await userEvent.click(await screen.findByRole('option', { name }));
};

beforeEach(() => { stubEventSource(); });

describe('status', () => {
  it('shows a dot with its word for the others, live', async () => {
    const api = mockApi(base);
    show();
    const row = await screen.findByRole('button', { name: /Available\s*Asha/ });
    expect(screen.getByRole('button', { name: /Not here\s*left/ })).toBeInTheDocument();
    await userEvent.click(row);
    expect(await screen.findByText('asha@acme.com')).toBeInTheDocument();
    const people = overview().people.map((p) => (p.email === 'asha@acme.com' ? { ...p, status: 'busy' as const } : p));
    api.set(`GET ${CHAT}`, overview({ people, threads: [direct('d-1', 'asha@acme.com')] }));
    tell('admin.chat', { type: 'status', thread: '' });
    expect(await screen.findByRole('button', { name: /Busy\s*Asha/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: 'Message someone' }));
    expect(within(await screen.findByRole('listbox')).getByRole('option', { name: /Busy\s*Asha/ })).toBeInTheDocument();
  });

  it('chooses one\'s own, and says when it cannot be kept', async () => {
    const api = mockApi({ ...base, [STATUS]: { status: 'offline' } });
    show();
    await choose(/Appear offline/);
    await waitFor(() => expect(api.to(STATUS)[0]?.body).toEqual({ status: 'offline' }));
    api.set(STATUS, { status: 500, body: { error: 'Database down' } });
    await choose(/Busy/);
    expect(await screen.findByText('Database down')).toBeInTheDocument();
  });
});
