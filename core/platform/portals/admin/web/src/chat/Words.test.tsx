import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { stubEventSource } from '../../../../../ui/src/test/eventSource.ts';
import { definition, owner } from '../fixtures.ts';
import type { Overview } from './api.ts';
import { readRecent } from './EmojiPicker.tsx';
import { call, CHAT, FakeSound, message, overview, stubRecorder, tell, thread } from './fakes.ts';
import { chime } from './sounds.ts';
import { TeamCalls } from './TeamCalls.tsx';
import { TeamChat } from './TeamChat.tsx';
import { cardLink, partsOf } from './Words.tsx';

const PAGE = `GET ${CHAT}/threads/c-1/messages`;
const SEND = `POST ${CHAT}/threads/c-1/messages`;
const page = (messages = [message()]) => ({ thread: thread(), messages, pinned: [], more: false, marks: [] });
const settings = (over: Partial<Overview['settings']> = {}) => overview({ settings: { enterSends: false, textSize: 'normal', sounds: false, ...over } });
const base = (over = {}) => ({
  [`GET ${CHAT}`]: overview(), [`GET ${CHAT}/calls`]: { items: [], ice: [] }, [`POST ${CHAT}/threads/c-1/read`]: { read: true }, [`POST ${CHAT}/received`]: {},
  [`POST ${CHAT}/threads/c-1/typing`]: {}, [PAGE]: page(), [SEND]: message({ id: 'm9' }), ...over,
});
const open = async () => {
  renderPage(<TeamChat title="Team chat" />, { definition, session: owner });
  await userEvent.click(await screen.findByRole('button', { name: /# sales/ }));
  await screen.findByRole('list', { name: 'Messages' });
};

beforeEach(() => { stubEventSource(); localStorage.clear(); });
afterEach(() => { vi.unstubAllGlobals(); });

describe('partsOf', () => {
  it('finds code and links, and leaves the rest as it is', () => {
    expect(partsOf('Hello\nyou')).toEqual([{ kind: 'text', text: 'Hello\nyou' }]);
    expect(partsOf('Run `npm i` now')).toEqual([{ kind: 'text', text: 'Run ' }, { kind: 'code', text: 'npm i' }, { kind: 'text', text: ' now' }]);
    expect(partsOf('See:\n```js\nlet a = `x`;\n```\nok')).toEqual([{ kind: 'text', text: 'See:' }, { kind: 'block', language: 'js', text: 'let a = `x`;' }, { kind: 'text', text: 'ok' }]);
    expect(partsOf('```one line```')).toMatchObject([{ kind: 'block' }]);
    expect(partsOf('Not closed ``` here')).toEqual([{ kind: 'text', text: 'Not closed ``` here' }]);
  });

  it('ends a link where the sentence goes on', () => {
    const link = (text: string) => partsOf(text).find((p) => p.kind === 'link')?.text;
    expect(link('Look (https://a.example/x), please')).toBe('https://a.example/x');
    expect(link('https://a.example/wiki/Tea_(drink).')).toBe('https://a.example/wiki/Tea_(drink)');
    expect(link('javascript:alert(1)')).toBeUndefined();
    expect(cardLink('http://a.example `https://b.example` https://c.example/?q=1')).toBe('https://c.example/?q=1');
  });
});

describe('words of a message', () => {
  it('shows code to copy, links, and a card with what the page says', async () => {
    const text = 'See https://tea.example/a and `x`\n```sql\nselect 1\n```\n```\nplain\n```';
    const api = mockApi(base({
      [PAGE]: page([message({ text }), message({ id: 'm2', text: 'https://two.example' }), message({ id: 'm3', text: 'https://none.example' })]),
      [`GET ${CHAT}/link-card`]: { card: { title: 'Best tea', description: 'Leaves', site: 'Tea House', host: 'tea.example' } },
    }));
    await open();
    const lines = await screen.findAllByRole('listitem', { name: 'Message of Asha' });
    const first = within(lines[0]!);
    expect(first.getByRole('link', { name: 'https://tea.example/a' })).toHaveAttribute('rel', 'noopener noreferrer nofollow');
    const card = await first.findByRole('link', { name: /Best tea/ });
    expect(card).toHaveAttribute('href', 'https://tea.example/a');
    expect(card).toHaveTextContent('Tea House · tea.example');
    expect(card).toHaveTextContent('Leaves');
    expect(api.calls.some((c) => c.query.get('url') === 'https://tea.example/a')).toBe(true);
    expect(first.getByRole('group', { name: 'Code' })).toHaveTextContent('plain');
    const write = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: write }, configurable: true });
    await userEvent.click(within(first.getByRole('group', { name: 'Code, sql' })).getByRole('button', { name: 'Copy code' }));
    expect(write).toHaveBeenCalledWith('select 1');
  });

  it('shows a short card, and none when the page says nothing', async () => {
    const api = mockApi(base({ [PAGE]: page([message({ text: 'https://two.example' })]), [`GET ${CHAT}/link-card`]: { card: { title: 'Two', description: '', site: 'two.example', host: 'two.example' } } }));
    await open();
    expect(await screen.findByRole('link', { name: 'two.example Two' })).toBeInTheDocument();
    api.set(`GET ${CHAT}/link-card`, { card: null });
    api.set(PAGE, page([message({ text: 'https://none.example' })]));
    tell('admin.chat', { type: 'changed', thread: 'c-1' });
    await screen.findByRole('link', { name: 'https://none.example' });
    await waitFor(() => expect(screen.queryByRole('link', { name: /Two/ })).not.toBeInTheDocument());
  });
});

describe('the emoji picker', () => {
  it('reacts with any emoji found by its name, and puts the last ones first', async () => {
    localStorage.setItem('dashapp.chat-emoji', '["🍵","gone"]');
    const api = mockApi(base({ [`POST ${CHAT}/messages/m1/reactions`]: message() }));
    await open();
    await userEvent.click(await screen.findByRole('button', { name: 'React' }));
    await userEvent.click(screen.getByRole('button', { name: 'All emoji' }));
    const picker = within(await screen.findByRole('dialog', { name: 'Emoji' }));
    expect(within(await picker.findByRole('group', { name: 'Used last' })).getAllByRole('button')).toHaveLength(1);
    fireEvent.click(picker.getByRole('tab', { name: 'Food and Drink' }));
    expect(await picker.findByRole('group', { name: 'Food and Drink' })).toBeInTheDocument();
    fireEvent.change(picker.getByRole('textbox', { name: 'Search an emoji' }), { target: { value: 'no such' } });
    expect(picker.getByText('No emoji has this name.')).toBeInTheDocument();
    fireEvent.change(picker.getByRole('textbox', { name: 'Search an emoji' }), { target: { value: 'uni corn' } });
    fireEvent.click(picker.getByRole('button', { name: 'unicorn' }));
    await waitFor(() => expect(api.to(`POST ${CHAT}/messages/m1/reactions`)[0]?.body).toEqual({ emoji: '🦄' }));
    expect(readRecent()).toEqual(['🦄', '🍵', 'gone']);
    localStorage.setItem('dashapp.chat-emoji', '{');
    expect(readRecent()).toEqual([]);
    localStorage.setItem('dashapp.chat-emoji', '{}');
    expect(readRecent()).toEqual([]);
    await userEvent.click(screen.getByRole('button', { name: 'React' }));
    await userEvent.click(screen.getByRole('button', { name: 'All emoji' }));
    await screen.findByRole('dialog', { name: 'Emoji' });
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Emoji' })).not.toBeInTheDocument());
  }, 20_000);

  it('puts one where the cursor is, and closes without one', async () => {
    mockApi(base());
    await open();
    const words = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Message' });
    await userEvent.type(words, 'Hi there');
    words.setSelectionRange(2, 2);
    await userEvent.click(screen.getByRole('button', { name: 'Emoji' }));
    const picker = within(await screen.findByRole('dialog', { name: 'Emoji' }));
    fireEvent.click(await picker.findByRole('button', { name: 'grinning face' }));
    expect(words).toHaveValue('Hi😀 there');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Emoji' })).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Emoji' }));
    await screen.findByRole('dialog', { name: 'Emoji' });
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Emoji' })).not.toBeInTheDocument());
  }, 20_000);
});

describe('chat settings', () => {
  it('are saved for the person', async () => {
    const SAVE = `PUT ${CHAT}/settings`;
    const api = mockApi(base({ [SAVE]: { enterSends: true, textSize: 'large', sounds: false } }));
    await open();
    await userEvent.click(screen.getByRole('button', { name: 'Chat settings' }));
    const box = within(await screen.findByRole('dialog', { name: 'Chat settings' }));
    await userEvent.click(box.getByRole('switch', { name: 'Enter sends the message' }));
    await userEvent.click(box.getByRole('combobox', { name: 'Size of the words' }));
    await userEvent.click(await screen.findByRole('option', { name: 'Large' }));
    await userEvent.click(box.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(SAVE)[0]?.body).toEqual({ enterSends: true, textSize: 'large', sounds: false }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Chat settings' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('let Enter send, once, and Shift with Enter make a new line', async () => {
    let arrive = () => {};
    const slow = new Promise<void>((done) => { arrive = done; });
    const api = mockApi(base({ [`GET ${CHAT}`]: settings({ enterSends: true }), [SEND]: async () => { await slow; return message(); } }));
    await open();
    const words = screen.getByRole('textbox', { name: 'Message' });
    await userEvent.type(words, 'One{Shift>}{Enter}{/Shift}two');
    expect(words).toHaveValue('One\ntwo');
    fireEvent.keyDown(words, { key: 'Enter', isComposing: true });
    expect(api.to(SEND)).toHaveLength(0);
    await userEvent.type(words, '{Enter}');
    await waitFor(() => expect(api.to(SEND)).toHaveLength(1));
    fireEvent.keyDown(words, { key: 'Enter' });
    await act(async () => arrive());
    await waitFor(() => expect(words).toHaveValue(''));
    expect(api.to(SEND)).toHaveLength(1);
    expect(api.to(SEND)[0]?.body).toMatchObject({ text: 'One\ntwo' });
  });

  it('let a message of someone else and a call make a sound', async () => {
    stubRecorder();
    mockApi(base({ [`GET ${CHAT}`]: settings({ sounds: true }) }));
    await open();
    tell('admin.chat', { type: 'message', thread: 'c-1', message: message({ from: 'owner@acme.com' }) });
    tell('admin.chat', { type: 'message', thread: 'other', message: message() });
    expect(FakeSound.all).toHaveLength(0);
    tell('admin.chat', { type: 'message', thread: 'c-1', message: message() });
    expect(FakeSound.all).toHaveLength(1);
    await waitFor(() => expect(FakeSound.all[0]!.closed).toBe(true), { timeout: 2000 });
  });

  it('ring until the call is taken or over', async () => {
    stubRecorder();
    mockApi(base({ [`GET ${CHAT}`]: settings({ sounds: true }) }));
    renderPage(<TeamCalls title="Team calls" />, { definition, session: owner });
    await screen.findByText('No call yet.');
    tell('admin.call', { type: 'ring', call: call() });
    await screen.findByRole('dialog', { name: 'Asha is calling' });
    expect(FakeSound.all).toHaveLength(1);
    await waitFor(() => expect(FakeSound.all).toHaveLength(2), { timeout: 4000 });
    tell('admin.call', { type: 'left', call: call({ status: 'missed' }) });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  }, 10_000);

  it('stay silent where the browser has no sound', () => {
    vi.stubGlobal('AudioContext', undefined);
    expect(() => chime('message')).not.toThrow();
  });
});
