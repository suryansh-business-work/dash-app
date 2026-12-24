import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import { CHAT, message, overview, thread } from './fakes.ts';
import { MOST_CHOSEN } from './Selection.tsx';
import { TeamChat } from './TeamChat.tsx';

const FORWARD = `POST ${CHAT}/messages/forward`;
const BACK = `POST ${CHAT}/messages/take-back`;
const direct = thread({ id: 'd-1', kind: 'direct', with: 'asha@acme.com', name: '' });
const mine = message({ id: 'm2', from: 'owner@acme.com', text: 'Mine', forwardedFrom: 'asha@acme.com' });
const gone = message({ id: 'm3', deletedAt: '2026-12-20T12:00:00Z', text: '' });
const base = (messages = [message(), mine, gone], over = {}) => ({
  [`GET ${CHAT}`]: overview({ threads: [thread(), direct, thread({ id: 'c-2', name: 'old', archived: true })] }),
  [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [`POST ${CHAT}/threads/c-1/read`]: { read: true },
  [`GET ${CHAT}/threads/c-1/messages`]: { thread: thread(), messages, pinned: [], more: false, marks: [] }, ...over,
});
const open = async () => {
  renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: /# sales/ }));
  await screen.findByRole('list', { name: 'Messages' });
};
const more = async (who: string, name: string) => {
  await userEvent.click((await screen.findAllByRole('button', { name: 'More' }))[who === 'Asha' ? 0 : 1]!);
  await userEvent.click(await screen.findByRole('menuitem', { name }));
  await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
};
const clipboard = (writeText: (words: string) => Promise<void>) => Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
const pick = async (name: string) => {
  await userEvent.click(screen.getByRole('combobox', { name: /^To/ }));
  await userEvent.click(await screen.findByRole('option', { name }));
};

beforeEach(() => { stubEventSource(); });

describe('forwarding, copying and choosing messages', () => {
  it('copies one message, and says when the browser blocks it', async () => {
    mockApi(base());
    await open();
    expect(screen.getByText('Forwarded, first written by Asha')).toBeInTheDocument();
    const copied = vi.fn(async () => undefined);
    clipboard(copied);
    await more('Asha', 'Copy');
    expect(copied).toHaveBeenCalledWith('Hello');
    expect(await screen.findByText('Copied.')).toBeInTheDocument();
    clipboard(() => Promise.reject(new Error('no')));
    await more('Asha', 'Copy');
    expect(await screen.findByText('Copying was blocked by the browser.')).toBeInTheDocument();
  });

  it('forwards one message to a conversation and a person', async () => {
    const api = mockApi(base(undefined, { [FORWARD]: { forwarded: 1, to: ['c-1', 'd-9'] } }));
    await open();
    await more('Asha', 'Forward');
    const dialog = within(await screen.findByRole('dialog', { name: 'Forward the message' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Forward' }));
    expect(await dialog.findByText('Choose a conversation or a person')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('combobox', { name: /^To/ }));
    expect((await screen.findAllByRole('option')).map((o) => o.textContent)).toEqual(['# sales', 'Asha', 'ravi']);
    await userEvent.click(screen.getByRole('option', { name: '# sales' }));
    await pick('ravi');
    await userEvent.click(dialog.getByRole('button', { name: 'Forward' }));
    await waitFor(() => expect(api.to(FORWARD)[0]?.body).toEqual({ messages: ['m1'], threads: ['c-1'], people: ['ravi@acme.com'] }));
    expect(await screen.findByText('Forwarded.')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('chooses several to copy, forward or take back', async () => {
    const copied = vi.fn(async (_: string) => undefined);
    clipboard(copied);
    const api = mockApi(base(undefined, { [BACK]: { status: 500, body: { error: 'Database down' } } }));
    await open();
    await more('Asha', 'Select');
    const bar = within(screen.getByRole('toolbar', { name: 'Chosen messages' }));
    expect(bar.getByText('1 chosen')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Reply' })).not.toBeInTheDocument();
    expect(screen.getAllByRole('checkbox')).toHaveLength(2);
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose the message of Asha: Hello' }));
    expect(bar.getByRole('button', { name: 'Copy' })).toBeDisabled();
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose the message of Asha: Hello' }));
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose the message of Olga: Mine' }));

    await userEvent.click(bar.getByRole('button', { name: 'Forward' }));
    const dialog = within(await screen.findByRole('dialog', { name: 'Forward 2 messages' }));
    await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const ask = async (answer: string) => {
      await userEvent.click(bar.getByRole('button', { name: 'Take back' }));
      await userEvent.click(within(await screen.findByRole('dialog', { name: 'Take 2 messages back?' })).getByRole('button', { name: answer }));
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    };
    await ask('Cancel');
    expect(api.to(BACK)).toHaveLength(0);
    await ask('Take back');
    expect(await screen.findByText('Database down')).toBeInTheDocument();
    api.set(BACK, { takenBack: 2 });
    await ask('Take back');
    expect(api.to(BACK)[1]?.body).toEqual({ messages: ['m1', 'm2'] });
    await waitFor(() => expect(screen.queryByRole('toolbar')).not.toBeInTheDocument());

    await more('Asha', 'Select');
    await userEvent.click(screen.getByRole('checkbox', { name: 'Choose the message of Olga: Mine' }));
    await userEvent.click(within(screen.getByRole('toolbar')).getByRole('button', { name: 'Copy' }));
    await waitFor(() => expect(copied.mock.calls[0]![0]).toMatch(/^\[.+\] Asha: Hello\n\[.+\] Olga: Mine$/));
    await waitFor(() => expect(screen.queryByRole('toolbar')).not.toBeInTheDocument());
  });

  it('lets a member take back only their own, and chooses at most as many as the server takes', async () => {
    const many = Array.from({ length: MOST_CHOSEN + 1 }, (_, i) => message({ id: `x${i}`, text: `n${i}`, from: i ? 'asha@acme.com' : 'owner@acme.com' }));
    mockApi(base(many, { [`GET ${CHAT}`]: overview({ manages: false }) }));
    await open();
    await userEvent.click((await screen.findAllByRole('button', { name: 'More' }))[0]!);
    await userEvent.click(await screen.findByRole('menuitem', { name: 'Select' }));
    const back = () => within(screen.getByRole('toolbar')).getByRole('button', { name: 'Take back' });
    expect(back()).toBeEnabled();
    const boxes = screen.getAllByRole('checkbox', { hidden: true });
    for (const box of boxes.slice(1)) box.click();
    await screen.findByText(`${MOST_CHOSEN} chosen`);
    expect(back()).toBeDisabled();
    expect(await screen.findByText(`Choose at most ${MOST_CHOSEN} messages at once.`)).toBeInTheDocument();
  });
});
