import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Chats, quietLine } from './Chats.tsx';
import { API, chat, detail, FakeStream, line, number, renderAt, run, template } from './fixtures.tsx';

beforeEach(() => { FakeStream.all = []; vi.stubGlobal('EventSource', FakeStream); });

const LIST = `GET ${API}/chats`;
const ONE = `GET ${API}/chats/c1`;
const page = (items = [chat()], total = items.length) => ({ items, total, counts: { all: total, waiting: 1, quiet: 0 } });
const base = { [`GET ${API}/numbers`]: { items: [number()] }, [LIST]: page(), [ONE]: detail() };
const AT = '/o/acme/chats?chat=c1';

describe('the list of chats', () => {
  it('shows who waits, and opens a chat', async () => {
    const api = mockApi({ ...base, [LIST]: page([chat(), chat({ id: 'c2', name: '', waiting: true, waitingSince: '2026-12-10T10:00:00Z', quiet: true, lastBy: 'bot' }), chat({ id: 'c3', name: 'Mira', quiet: true })]) });
    renderAt(<Chats title="Live chats" />, '/o/acme/chats');
    const list = within(await screen.findByRole('list', { name: 'Chats' }));
    expect(list.getByText('+919876543210')).toBeInTheDocument();
    expect(list.getByText('Waiting')).toBeInTheDocument();
    expect(list.getByText(/^Since .*2026/)).toBeInTheDocument();
    expect(list.getByText('Person')).toBeInTheDocument();
    expect(list.getByText('Us: Hello')).toBeInTheDocument();
    expect(screen.getByText('Choose a chat to read it.')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Waiting for a person (1)' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'With a bot (0)' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'Waiting for a person (1)' }));
    expect(screen.getByLabelText('address')).toHaveTextContent('/o/acme/chats?view=waiting');
    await userEvent.click(screen.getByRole('tab', { name: 'All (3)' }));
    await userEvent.click(list.getByRole('button', { name: /Ravi/ }));
    expect(await screen.findByRole('log', { name: 'Chat with Ravi' })).toBeInTheDocument();
    expect(screen.getByLabelText('address')).toHaveTextContent(AT);
    await userEvent.click(screen.getByText('All chats'));
    expect(screen.getByLabelText('address')).toHaveTextContent('/o/acme/chats');
    expect(api.to(LIST)[0]!.query.get('view')).toBe('all');
  });

  it('is narrowed by view, number and words, and grows', async () => {
    const api = mockApi({ ...base, [`GET ${API}/numbers`]: { items: [number(), { ...number({ number: '+911', label: null }), id: 'n2' }] }, [LIST]: page([chat()], 60) });
    renderAt(<Chats title="Live chats" />, '/o/acme/chats');
    const last = () => Object.fromEntries(api.to(LIST).at(-1)!.query);
    await userEvent.click(await screen.findByRole('button', { name: 'Show more' }));
    await waitFor(() => expect(last().pageSize).toBe('100'));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Show more' })).toBeNull());
    await userEvent.click(screen.getByRole('tab', { name: /^Waiting/ }));
    await waitFor(() => expect(last()).toEqual({ view: 'waiting', pageSize: '30' }));
    await userEvent.click(screen.getByRole('combobox', { name: 'Number' }));
    await userEvent.click(screen.getByRole('option', { name: '+911' }));
    await waitFor(() => expect(last().number).toBe('+911'));
    await userEvent.type(screen.getByLabelText('Search'), 'ravi');
    await waitFor(() => expect(last().q).toBe('ravi'));
  });

  it('says when it is empty or could not be read', async () => {
    const api = mockApi({ ...base, [LIST]: { status: 500, body: { error: 'Try later' } }, [ONE]: { status: 404, body: { error: 'No such chat.' } } });
    renderAt(<Chats title="Live chats" />, AT);
    expect(await screen.findByText('Try later')).toBeInTheDocument();
    expect(await screen.findByText('No such chat.')).toBeInTheDocument();
    api.set(LIST, page([]));
    await userEvent.click(screen.getAllByRole('button', { name: 'Try again' })[0]!);
    expect(await screen.findByText('No chats here.')).toBeInTheDocument();
  });
});

describe('a chat', () => {
  it('says why bots are quiet', () => {
    expect(quietLine(chat({ quietWhy: 'person', quietBy: 'max@acme.com' }))).toBe('A person answered (max@acme.com). Bots stay quiet until the chat is given back.');
    expect(quietLine(chat({ quietWhy: 'limit', quietUntil: '2026-12-10T11:00:00Z' }))).toMatch(/^Too many bot messages in a short time. Bots stay quiet until .*2026/);
  });

  it('goes on by itself as messages come and reports arrive', async () => {
    const api = mockApi(base);
    renderAt(<Chats title="Live chats" />, AT);
    expect(await screen.findByText('Message 5')).toBeInTheDocument();
    const stream = FakeStream.all[0]!;
    const reads = () => [api.to(LIST).length, api.to(ONE).length];
    expect(reads()).toEqual([1, 1]);
    stream.tell('agents.chat', { chat: 'c1' });
    await waitFor(() => expect(reads()).toEqual([2, 2]));
    stream.tell('agents.chat', { chat: 'other' });
    await waitFor(() => expect(reads()).toEqual([3, 2]));
    stream.tell('record', { module: 'messages' });
    await waitFor(() => expect(reads()).toEqual([3, 3]));
    stream.tell('record', { module: 'contacts' });
    stream.tell('resync', {});
    await waitFor(() => expect(reads()).toEqual([4, 4]));
  });

  it('reloads only the list when no chat is open', async () => {
    const api = mockApi(base);
    renderAt(<Chats title="Live chats" />, '/o/acme/chats');
    await screen.findByRole('button', { name: /Ravi/ });
    FakeStream.all[0]!.tell('record', { module: 'messages' });
    FakeStream.all[0]!.tell('resync', {});
    await waitFor(() => expect(api.to(LIST)).toHaveLength(2));
    expect(api.to(ONE)).toHaveLength(0);
  });

  it('takes an answer, a file and a template', async () => {
    const api = mockApi({ ...base, [`GET ${API}/templates`]: { items: [template({ variables: 1 })] }, [`POST ${API}/chats/c1/reply`]: detail() });
    renderAt(<Chats title="Live chats" />, AT);
    const form = within(await screen.findByRole('form', { name: 'Answer' }));
    const send = form.getByRole('button', { name: 'Send' });
    const kind = async (name: string) => {
      await userEvent.click(form.getByRole('combobox', { name: 'Send' }));
      await userEvent.click(screen.getByRole('option', { name }));
    };
    expect(send).toBeDisabled();
    expect(form.getByText('Bots stay quiet here for 4 h after you answer.')).toBeInTheDocument();
    await userEvent.type(form.getByLabelText('Message'), 'Hello');
    await userEvent.click(send);
    await waitFor(() => expect(form.getByLabelText('Message')).toHaveValue(''));
    await kind('A file');
    await userEvent.click(form.getByRole('combobox', { name: 'Kind of file' }));
    await userEvent.click(screen.getByRole('option', { name: 'Document' }));
    await userEvent.type(form.getByLabelText('Address of the file'), 'https://x.test/a.pdf');
    await userEvent.type(form.getByLabelText('Text under it'), 'Menu');
    await userEvent.click(send);
    await waitFor(() => expect(form.getByLabelText('Address of the file')).toHaveValue(''));
    await kind('A template');
    await userEvent.type(form.getByLabelText('Template name'), 'welcome');
    await userEvent.type(form.getByLabelText('Values of its parameters, one a line'), 'Ravi');
    api.set(`POST ${API}/chats/c1/reply`, { status: 422, body: { error: 'The chat is busy. Try again.' } });
    await userEvent.click(send);
    expect(await screen.findByText('The chat is busy. Try again.')).toBeInTheDocument();
    expect(form.getByLabelText('Values of its parameters, one a line')).toHaveValue('Ravi');
    expect(api.to(`POST ${API}/chats/c1/reply`).map((c) => c.body)).toEqual([
      { text: 'Hello' }, { text: 'Menu', mediaUrl: 'https://x.test/a.pdf', mediaType: 'document' }, { text: 'Ravi', template: 'welcome' },
    ]);
    api.set(`POST ${API}/chats/c1/reply`, detail());
    await userEvent.clear(form.getByLabelText('Template name'));
    await userEvent.type(form.getByLabelText('Template name'), 'welcome_back');
    await userEvent.type(form.getByLabelText('Address of the file it opens with'), 'https://x.test/a.png');
    await userEvent.click(send);
    await waitFor(() => expect(form.getByLabelText('Template name')).toHaveValue(''));
    expect(api.to(`POST ${API}/chats/c1/reply`).at(-1)!.body).toEqual({ text: 'Ravi', template: 'welcome_back', mediaUrl: 'https://x.test/a.png' });
  });

  it('takes only a template after a day, and nothing from who opted out', async () => {
    const api = mockApi({ ...base, [ONE]: detail({ chat: chat({ freeTextUntil: null }), quietHours: 0, contact: null }) });
    renderAt(<Chats title="Live chats" />, AT);
    expect(await screen.findByText(/more than 24 hours old/)).toBeInTheDocument();
    expect(screen.getByLabelText('Template name')).toBeInTheDocument();
    expect(screen.getByText('Bots stay quiet here until you give the chat back.')).toBeInTheDocument();
    expect(screen.queryByText('Tags')).toBeNull();
    api.set(ONE, detail({ refused: 'This person opted out of messages.', lines: [] }));
    FakeStream.all[0]!.tell('agents.chat', { chat: 'c1' });
    expect(await screen.findByText('This person opted out of messages.')).toBeInTheDocument();
    expect(screen.getByText('No messages yet.')).toBeInTheDocument();
    expect(screen.queryByRole('form', { name: 'Answer' })).toBeNull();
  });

  it('is taken for some hours, its run stopped, and given back', async () => {
    const quiet = chat({ quiet: true, quietWhy: 'paused', quietBy: 'asha@acme.com', quietUntil: '2026-12-11T10:00:00Z' });
    const api = mockApi({ ...base, [ONE]: detail({ runs: [run()] }), [`POST ${API}/runs/r1/cancel`]: {}, [`POST ${API}/chats/c1/pause`]: {}, [`POST ${API}/chats/c1/release`]: {} });
    renderAt(<Chats title="Live chats" />, AT);
    expect(await screen.findByRole('link', { name: 'Front desk' })).toHaveAttribute('href', '/o/acme/runs?run=r1');
    api.set(ONE, detail());
    await userEvent.click(screen.getByRole('button', { name: 'Stop Front desk' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Stop Front desk' })).toBeNull());
    await userEvent.click(screen.getByRole('combobox', { name: 'For' }));
    await userEvent.click(screen.getByRole('option', { name: 'Until it is given back' }));
    api.set(ONE, detail({ chat: quiet }));
    await userEvent.click(screen.getByRole('button', { name: 'Take the chat' }));
    expect(await screen.findByText(/^Bots are paused here \(asha@acme.com\)/)).toBeInTheDocument();
    expect(api.to(`POST ${API}/chats/c1/pause`)[0]!.body).toEqual({ hours: 0 });
    api.set(ONE, detail({ chat: { ...quiet, waiting: true, waitingWhy: 'message', waitingSince: '2026-12-10T10:00:00Z' } }));
    FakeStream.all[0]!.tell('agents.chat', { chat: 'c1' });
    expect((await screen.findByText(/^They wrote while bots are quiet\. Waiting since .*2026/)).closest('.MuiAlert-root')).toHaveClass('MuiAlert-colorWarning');
    api.set(ONE, detail());
    await userEvent.click(screen.getByRole('button', { name: 'Give back to the bots' }));
    expect(await screen.findByRole('button', { name: 'Take the chat' })).toBeInTheDocument();
  });

  it('reads older messages page by page', async () => {
    Element.prototype.scrollIntoView = vi.fn();
    const api = mockApi({ ...base, [ONE]: (c: { query: URLSearchParams }) => {
      const before = c.query.get('before');
      if (before === '5') return detail({ lines: [line(3), line(4)], more: true });
      if (before === '3') return detail({ lines: [line(1), line(2)], more: false });
      return detail({ more: true });
    } });
    renderAt(<Chats title="Live chats" />, AT);
    await userEvent.click(await screen.findByRole('button', { name: 'Older messages' }));
    expect(await screen.findByText('Message 3')).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: 'Older messages' }));
    expect(await screen.findByText('Message 1')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Older messages' })).toBeNull());
    expect(screen.getAllByText(/^Message \d/).map((e) => e.textContent)).toEqual(['Message 1', 'Message 2', 'Message 3', 'Message 4', 'Message 5']);
    // The newest lines may be gone from the first page later on: nothing is shown twice.
    api.set(ONE, detail({ lines: [], more: false }));
    FakeStream.all[0]!.tell('agents.chat', { chat: 'c1' });
    expect(await screen.findByText('No messages yet.')).toBeInTheDocument();
    Reflect.deleteProperty(Element.prototype, 'scrollIntoView');
  });
});
