import { mockApi } from '@dashapp/platform-ui/testing';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PublicPage } from './PublicPage.tsx';

const BASE = '/api/public/o/acme/support';
const CHATS = `POST ${BASE}/chats`;
const KEPT = 'dashapp.chat.acme';
const info = { org: 'Acme Corp', extras: ['chat'], chatWelcome: 'Hi! How can we help?', files: { maxMb: 10, screenshots: 5 }, problem: { categories: [], question: '', hint: '', minLength: 10 } };
const you = (body: string, at = '2026-12-10T10:00:00Z') => ({ id: `y-${body}`, who: 'you', name: null, body, files: 0, at });
const said = (who: string, name: string | null, body: string) => ({ id: `${who}-${body}`, who, name, body, files: 0, at: '2026-12-10T10:01:00Z' });
const view = (over: object = {}) => ({ chatNo: 'CH-1', status: 'waiting', agent: null, withAi: false, typing: false, readAt: null, rating: null, mayReply: true, welcome: 'Welcome to Acme', messages: [you('Where is my order?')], ...over });
const opens = (more: Parameters<typeof mockApi>[0]) => mockApi({ [`GET ${BASE}`]: info, ...more });
const show = (query = '?tab=chat') => {
  window.history.replaceState(null, '', `/help/acme${query}`);
  return render(<PublicPage page={{ kind: 'help', org: 'acme' }} />);
};
/** Holds the answers to `step` until the test lets them go. */
function hold(step: string) {
  let go: () => void = () => undefined;
  const gate = new Promise<void>((done) => { go = done; });
  const real = fetch;
  vi.stubGlobal('fetch', async (input: string, init?: RequestInit) => {
    if (input.endsWith(step)) await gate;
    return real(input, init);
  });
  return () => act(async () => { go(); });
}
const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));
const write = (text: string) => fireEvent.change(screen.getByLabelText('Message'), { target: { value: text } });

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
  window.history.replaceState(null, '', '/');
});

describe('Starting a chat', () => {
  it('needs only a message, keeps the key here, and says which page it came from', async () => {
    const api = opens({ [CHATS]: { status: 422, body: { error: 'Check the highlighted fields.', fields: { email: 'Use your own email' } } }, [`${CHATS}/look`]: view() });
    show('?tab=chat&from=https%3A%2F%2Fshop.test%2Foffers');
    expect(await screen.findByText('Hi! How can we help?')).toBeInTheDocument();
    await press('Start the chat');
    expect(await screen.findByText('Write a message')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Your message'), { target: { value: 'Where is my order?' } });
    fireEvent.change(screen.getByLabelText('Your name (optional)'), { target: { value: 'Asha' } });
    fireEvent.change(screen.getByLabelText(/^Email/), { target: { value: 'asha@example.com' } });
    await press('Start the chat');
    expect(await screen.findByText('Use your own email')).toBeInTheDocument();
    api.set(CHATS, () => { throw new TypeError('Failed to fetch'); });
    await press('Start the chat');
    expect(await screen.findByText('Failed to fetch')).toBeInTheDocument();
    api.set(CHATS, { status: 201, body: { ...view(), key: 'secret-key' } });
    await press('Start the chat');
    expect(await screen.findByText('Welcome to Acme')).toBeInTheDocument();
    expect(screen.getByText('Where is my order?')).toBeInTheDocument();
    expect(screen.getByText('A person from our team will answer you here.')).toBeInTheDocument();
    expect(api.to(CHATS).at(-1)?.body).toEqual({ visitor: 'Asha', email: 'asha@example.com', message: 'Where is my order?', website: '', pageUrl: 'https://shop.test/offers' });
    expect(localStorage.getItem(KEPT)).toBe('secret-key');
    expect(api.to(`${CHATS}/look`)[0]?.body).toEqual({ key: 'secret-key', typing: false });
  });

  it('says before and in the chat that the team is away', async () => {
    const away = 'Back at nine.';
    const api = opens({ [`GET ${BASE}`]: { ...info, chatAway: away }, [CHATS]: { status: 201, body: { ...view({ away }), key: 'k' } }, [`${CHATS}/look`]: view({ away, withAi: true, messages: [] }) });
    show();
    expect(await screen.findByText(away)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Your message'), { target: { value: 'Hello?' } });
    await press('Start the chat');
    expect(await screen.findByText('An AI assistant answers while our team is away.')).toBeInTheDocument();
    expect(screen.getByText(away)).toBeInTheDocument();
    api.set(`${CHATS}/person`, view({ away }));
    await press('Talk to a person');
    expect(await screen.findByText('Our team will answer you here when it is back.')).toBeInTheDocument();
    api.set(`${CHATS}/messages`, view({ away, agent: 'Sam', status: 'active' }));
    write('Thanks');
    await press('Send');
    expect(await screen.findByText('You are chatting with Sam.')).toBeInTheDocument();
    expect(screen.queryByText(away)).not.toBeInTheDocument();
  });

  it('says when the chat closes by itself, and lets AI answer after our own line', async () => {
    const steps = view({ withAi: true, closesAt: '2026-12-10T11:00:00Z', messages: [you('Where is my order?'), said('notice', null, 'Nobody could answer yet.')] });
    localStorage.setItem(KEPT, 'k');
    const api = opens({ [`${CHATS}/look`]: steps, [`${CHATS}/assistant`]: view({ withAi: true, messages: [you('Where is my order?'), said('ai', 'Assistant', 'On its way.')] }) });
    show();
    expect(await screen.findByText('On its way.')).toBeInTheDocument();
    expect(api.to(`${CHATS}/assistant`)).toHaveLength(1);
  });

  it('asks AI nothing in a closed chat', async () => {
    localStorage.setItem(KEPT, 'k');
    const api = opens({ [`${CHATS}/look`]: view({ withAi: true, status: 'closed', rating: 4 }) });
    show();
    expect(await screen.findByText('This chat is closed.')).toBeInTheDocument();
    expect(api.to(`${CHATS}/assistant`)).toHaveLength(0);
  });

  it('names the time a quiet chat closes', async () => {
    localStorage.setItem(KEPT, 'k');
    opens({ [`${CHATS}/look`]: view({ status: 'active', agent: 'Sam', closesAt: '2026-12-10T11:00:00Z' }) });
    show();
    expect(await screen.findByText(/^This chat closes by itself on .* when nobody writes\.$/)).toBeInTheDocument();
  });

  it('takes no page that is not a web address, and thanks a program that filled the hidden box', async () => {
    const api = opens({ [CHATS]: { message: 'Thanks! We will answer you here.' } });
    show('?tab=chat&from=javascript%3Aalert(1)');
    fireEvent.change(await screen.findByLabelText('Your message'), { target: { value: 'Buy now' } });
    fireEvent.change(screen.getByLabelText('Website'), { target: { value: 'spam' } });
    await press('Start the chat');
    expect(await screen.findByText('Thanks! We will answer you here.')).toBeInTheDocument();
    expect(api.to(CHATS)[0]?.body).toEqual({ visitor: '', email: '', message: 'Buy now', website: 'spam' });
    expect(localStorage.getItem(KEPT)).toBeNull();
  });

  it('works in a browser that keeps nothing', async () => {
    const blocked = () => { throw new Error('blocked'); };
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(blocked);
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(blocked);
    opens({ [CHATS]: { status: 201, body: { ...view(), key: 'k' } }, [`${CHATS}/look`]: view() });
    show();
    fireEvent.change(await screen.findByLabelText('Your message'), { target: { value: 'Hello' } });
    await press('Start the chat');
    expect(await screen.findByText('Where is my order?')).toBeInTheDocument();
  });
});

describe('The live stream', () => {
  beforeEach(() => {
    localStorage.setItem(KEPT, 'k1');
    vi.useFakeTimers({ shouldAdvanceTime: true });
  });
  const LIVE = `${CHATS}/live`;
  const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  /** A stream the test writes to. */
  function stream() {
    let out: ReadableStreamDefaultController<Uint8Array>;
    const body = new ReadableStream<Uint8Array>({ start: (c) => { out = c; } });
    const words = new TextEncoder();
    return { answer: () => new Response(body), say: (text: string) => act(async () => { out.enqueue(words.encode(text)); }), end: () => act(async () => { out.close(); }) };
  }
  const CHANGED = 'event: changed\ndata: {}\n\n';

  it('looks when the chat changed, and rests while it did not', async () => {
    const live = stream();
    const api = opens({ [`${CHATS}/look`]: view(), [LIVE]: live.answer });
    const looks = () => api.to(`${CHATS}/look`).length;
    const { unmount } = show();
    await screen.findByText('Where is my order?');
    expect(api.to(LIVE)[0]?.body).toEqual({ key: 'k1' });
    expect(api.to(LIVE)[0]?.query.size).toBe(0);
    await live.say(CHANGED);
    await wait(10);
    const before = looks();
    await wait(12_000);
    expect(looks()).toBe(before);
    // Still there for the team.
    await wait(8_000);
    expect(looks()).toBe(before + 1);
    // Kept alive, then news in two pieces.
    await live.say(':\n\nevent: cha');
    await wait(10);
    expect(looks()).toBe(before + 1);
    api.set(`${CHATS}/look`, view({ agent: 'Ravi', status: 'active', typing: true }));
    await live.say('nged\ndata: {}\n\n');
    expect(await screen.findByText('Ravi is typing…')).toBeInTheDocument();
    // Somebody types: the page asks often, to see it stop.
    api.set(`${CHATS}/look`, view({ agent: 'Ravi', status: 'active' }));
    await wait(4_100);
    expect(await screen.findByText('You are chatting with Ravi.')).toBeInTheDocument();
    // The page is left: nobody listens again.
    unmount();
    await live.end();
    await wait(60_100);
    expect(api.to(LIVE)).toHaveLength(1);
  });

  it('reads nothing while nobody sees the page', async () => {
    const live = stream();
    const api = opens({ [`${CHATS}/look`]: view(), [LIVE]: live.answer });
    show();
    await screen.findByText('Where is my order?');
    await live.say(CHANGED);
    await wait(10);
    const before = api.to(`${CHATS}/look`).length;
    const seen = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    await live.say(CHANGED);
    await wait(20_000);
    expect(api.to(`${CHATS}/look`)).toHaveLength(before);
    seen.mockReturnValue('visible');
    await act(async () => { document.dispatchEvent(new Event('visibilitychange')); });
    await waitFor(() => expect(api.to(`${CHATS}/look`)).toHaveLength(before + 1));
  });

  it('asks every few seconds while there is no stream, and listens again', async () => {
    const live = stream();
    const api = opens({ [`${CHATS}/look`]: view(), [LIVE]: { status: 429, body: { error: 'Too many pages' } } });
    const { unmount } = show();
    await screen.findByText('Where is my order?');
    const before = api.to(`${CHATS}/look`).length;
    api.set(LIVE, () => { throw new TypeError('Failed to fetch'); });
    await wait(5_100);
    expect(api.to(LIVE)).toHaveLength(2);
    expect(api.to(`${CHATS}/look`)).toHaveLength(before + 1);
    api.set(LIVE, live.answer);
    await wait(15_100);
    expect(api.to(LIVE)).toHaveLength(3);
    await live.say(CHANGED);
    await live.end();
    await wait(5_100);
    expect(api.to(LIVE)).toHaveLength(4);
    unmount();
    await wait(60_100);
    expect(api.to(LIVE)).toHaveLength(4);
  });
});

describe('A chat going on', () => {
  beforeEach(() => localStorage.setItem(KEPT, 'k1'));

  it('asks AI for its answer, then gives the chat to a person', async () => {
    const answered = view({ withAi: true, messages: [you('Where is my order?'), said('ai', 'Assistant', 'It left today.')] });
    const api = opens({ [`${CHATS}/look`]: view({ withAi: true }), [`${CHATS}/assistant`]: answered });
    const letGo = hold('/assistant');
    show();
    expect(await screen.findByText('The assistant is writing…')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled();
    expect(screen.getByText('An AI assistant answers first. You can ask for a person at any time.')).toBeInTheDocument();
    await letGo();
    expect(await screen.findByText('It left today.')).toBeInTheDocument();
    expect(screen.getByText(/^Assistant \(AI\) · /)).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('The assistant is writing…')).not.toBeInTheDocument());
    api.set(`${CHATS}/person`, view({ messages: [said('notice', null, 'A colleague was told.')] }));
    await press('Talk to a person');
    expect(await screen.findByText('A colleague was told.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Talk to a person' })).not.toBeInTheDocument();
    expect(api.to(`${CHATS}/assistant`)).toHaveLength(1);
  });

  it('says when the assistant could not be asked', async () => {
    opens({ [`${CHATS}/look`]: view({ withAi: true }), [`${CHATS}/assistant`]: { status: 503, body: { error: 'Try again in a minute' } } });
    show();
    expect(await screen.findByText('Try again in a minute')).toBeInTheDocument();
    expect(screen.getByText('Where is my order?')).toBeInTheDocument();
  });

  it('sends with Enter, shows what was read, and says who is typing', async () => {
    const api = opens({ [`${CHATS}/look`]: view({ status: 'active', agent: 'Ravi', readAt: '2026-12-10T10:00:30Z' }), [`${CHATS}/messages`]: { status: 429, body: { error: 'Too many messages' } } });
    show();
    expect(await screen.findByText('You are chatting with Ravi.')).toBeInTheDocument();
    expect(screen.getByText(/ · Read$/)).toBeInTheDocument();
    const box = screen.getByLabelText('Message');
    fireEvent.keyDown(box, { key: 'Enter' });
    expect(await screen.findByText('Write a message or add a file')).toBeInTheDocument();
    write('Thanks');
    fireEvent.keyDown(box, { key: 'Enter', shiftKey: true });
    fireEvent.keyDown(box, { key: 'a' });
    expect(api.to(`${CHATS}/messages`)).toHaveLength(0);
    await press('Send');
    expect(await screen.findByText('Too many messages')).toBeInTheDocument();
    expect(box).toHaveValue('Thanks');
    api.set(`${CHATS}/messages`, view({ status: 'active', agent: 'Ravi', typing: true, messages: [you('Thanks', '2026-12-10T12:00:00Z')] }));
    const letGo = hold('/messages');
    fireEvent.keyDown(box, { key: 'Enter' });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Send' })).toBeDisabled());
    fireEvent.keyDown(box, { key: 'Enter' });
    await letGo();
    expect(await screen.findByText('Ravi is typing…')).toBeInTheDocument();
    expect(box).toHaveValue('');
    expect(api.to(`${CHATS}/messages`)).toHaveLength(2);
    expect(api.to(`${CHATS}/messages`)[1]?.body).toEqual({ key: 'k1', message: 'Thanks', files: [] });
    expect(screen.queryByText(/ · Read$/)).not.toBeInTheDocument();
  });

  it('looks again every few seconds, telling the team while the visitor writes', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = opens({ [`${CHATS}/look`]: view() });
    show();
    await screen.findByText('Where is my order?');
    write('One more');
    api.set(`${CHATS}/look`, view({ typing: true }));
    await act(async () => { await vi.advanceTimersByTimeAsync(4100); });
    expect(await screen.findByText('Our team is typing…')).toBeInTheDocument();
    expect(api.to(`${CHATS}/look`).map((c) => (c.body as { typing: boolean }).typing)).toContain(true);
    api.set(`${CHATS}/look`, { status: 500, body: { error: 'Chat is down' } });
    await act(async () => { await vi.advanceTimersByTimeAsync(8100); });
    expect(await screen.findByText('Chat is down')).toBeInTheDocument();
    expect(api.to(`${CHATS}/look`).at(-1)?.body).toEqual({ key: 'k1', typing: false });
    api.set(`${CHATS}/look`, view());
    await act(async () => { await vi.advanceTimersByTimeAsync(4100); });
    await waitFor(() => expect(screen.queryByText('Chat is down')).not.toBeInTheDocument());
    expect(screen.getByLabelText('Message')).toHaveValue('One more');
  });

  it('closes, takes a rating, and starts a new chat', async () => {
    const api = opens({
      [`${CHATS}/look`]: view(),
      [`${CHATS}/close`]: view({ status: 'closed', messages: [] }),
      [`${CHATS}/rating`]: view({ status: 'closed', rating: 4, mayReply: false, messages: [] }),
    });
    show();
    await screen.findByText('Where is my order?');
    await press('Close the chat');
    expect(await screen.findByText('This chat is closed.')).toBeInTheDocument();
    expect(screen.getByText('Writing opens this chat again.')).toBeInTheDocument();
    const box = within(screen.getByRole('group', { name: 'How did we do?' }));
    fireEvent.click(box.getByLabelText('4 stars'));
    await press('Send rating');
    expect(await screen.findByText('You gave us 4 of 5. Thank you!')).toBeInTheDocument();
    expect(api.to(`${CHATS}/rating`)[0]?.body).toEqual({ key: 'k1', rating: 4, comment: '' });
    expect(screen.queryByLabelText('Message')).not.toBeInTheDocument();
    await press('New chat');
    expect(await screen.findByRole('button', { name: 'Start the chat' })).toBeInTheDocument();
    expect(localStorage.getItem(KEPT)).toBeNull();
  });

  it('forgets a chat that is gone', async () => {
    opens({ [`${CHATS}/look`]: { status: 404, body: { error: 'This chat is not here any more.' } } });
    show();
    expect(await screen.findByRole('button', { name: 'Start the chat' })).toBeInTheDocument();
    expect(localStorage.getItem(KEPT)).toBeNull();
  });

  it('says why a chat does not open', async () => {
    opens({ [`${CHATS}/look`]: { status: 500, body: { error: 'Chat is down' } } });
    show();
    expect(await screen.findByText('Chat is down')).toBeInTheDocument();
    expect(localStorage.getItem(KEPT)).toBe('k1');
  });
});
