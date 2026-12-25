import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import type { Mark } from './api.ts';
import { definition, owner } from '../fixtures.ts';
import { CHAT, message, overview, tell, thread } from './fakes.ts';
import { TeamChat } from './TeamChat.tsx';

const mine = message({ from: 'owner@acme.com', text: 'Mine', at: '2026-12-20T10:00:00.5Z' });
const LATER = '2026-12-20T10:01:00Z';
const mark = (email: string, readAt: string | null, gotAt: string | null = LATER): Mark => ({ email, readAt, gotAt });
const open = async (members: string[], marks: Mark[] = []) => {
  const t = thread({ members });
  const api = mockApi({
    [`GET ${CHAT}`]: overview({ threads: [t] }), [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [`POST ${CHAT}/threads/c-1/read`]: { read: true }, [`POST ${CHAT}/received`]: { conversations: 1 },
    [`GET ${CHAT}/threads/c-1/messages`]: { thread: t, messages: [mine, message({ id: 'm2' }), message({ id: 'm3', from: 'owner@acme.com', deletedAt: LATER })], pinned: [], more: false, marks },
  });
  const view = renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: /# sales/ }));
  await screen.findByText('Mine');
  return { ...view, api };
};

beforeEach(() => { stubEventSource(); });

describe('delivered and seen', () => {
  it('goes from sent to delivered to seen as the others get and read it', async () => {
    const { api } = await open(['owner@acme.com', 'asha@acme.com', 'ravi@acme.com'], [mark('asha@acme.com', '2026-12-20T09:00:00Z', '2026-12-20T09:00:00Z')]);
    expect(await screen.findByText(/✓/)).toBeInTheDocument();
    expect(screen.getAllByText(/Sent/)).toHaveLength(1);
    await waitFor(() => expect(api.to(`POST ${CHAT}/received`)).toHaveLength(1));
    const lists = api.to(`GET ${CHAT}`).length;
    const says = (m: Mark, thread = 'c-1') => tell('admin.chat', { type: 'mark', thread, mark: m });
    says(mark('asha@acme.com', LATER), 'other');
    says(mark('asha@acme.com', null));
    expect(await screen.findByText(/Delivered to 1 of 2/)).toBeInTheDocument();
    says(mark('ravi@acme.com', null));
    expect(await screen.findByText(/Delivered$/)).toBeInTheDocument();
    says(mark('asha@acme.com', LATER));
    const some = await screen.findByText(/Seen by 1 of 2/);
    await userEvent.hover(some);
    expect(await screen.findByText('Seen by Asha')).toBeInTheDocument();
    says(mark('ravi@acme.com', LATER));
    expect(await screen.findByText(/Seen$/)).toBeInTheDocument();
    expect(api.to(`GET ${CHAT}`)).toHaveLength(lists);
  });

  it('says nothing when nobody else is there', async () => {
    await open(['owner@acme.com']);
    expect(screen.queryByText(/✓/)).not.toBeInTheDocument();
  });
});
