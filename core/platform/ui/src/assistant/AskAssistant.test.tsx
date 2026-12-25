import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse, session as base } from '../test/fixtures.ts';
import { renderPage } from '../testing.tsx';
import type { Session } from '../types.ts';
import { AskAssistant } from './AskAssistant.tsx';

const ai = { id: 'ai', name: 'AI', group: 'workspace', summary: 'Assistant', url: 'https://ai.dashapp.cloud/' };
const session: Session = { ...base, apps: [...base.apps, ai] };
const org = { ...base.orgs[0]!, portals: ['crm', 'ai'] };
const API = 'https://ai.dashapp.cloud/api/o/acme/assistant/';

const message = (extra: object = {}) => ({ id: 'm1', status: 'answered', question: 'Who owns the Pune deal?', answer: 'Meera.', doubt: '', sources: [], ...extra });
const chat = (messages: object[], actions: object[] = []) => ({ chat: { id: 'c 1' }, messages, actions, handovers: [] });
const start = (extra: object = {}) => ({ name: 'Dash', greeting: 'Hello, ask me.', shut: null, ...extra });
const hit = (id: string, title: string) => ({
  module: 'deals', moduleName: 'Deals', singular: 'Deal', id, title, matches: [], facts: ['Owner: Meera'], score: 50, updatedAt: '', section: 'deals', via: null,
});

type Answer = () => Response | Promise<Response>;
/** Answers of the assistant by part, in order (the last one stays), and the records every portal finds. */
function server(parts: Record<string, Answer[]>, records: object[] = []) {
  const fetcher = vi.fn(async (input: string, init?: RequestInit) => {
    if (input.includes('/search?')) return jsonResponse({ portal: { id: 'crm', name: 'CRM' }, query: '', pages: [], records: input.startsWith('/') ? records : [], modules: [], truncated: false });
    const part = input.slice(API.length);
    const queue = parts[part];
    if (!queue) throw new Error(`${init?.method} ${input}`);
    return (queue.length > 1 ? queue.shift()! : queue[0]!)();
  });
  vi.stubGlobal('fetch', fetcher);
  const sent = (part: string) => fetcher.mock.calls.filter(([url]) => url === API + part).map(([, init]) => JSON.parse(String(init?.body)) as Record<string, unknown>);
  return { fetcher, sent };
}
const says = (body: unknown, status = 200): Answer => () => jsonResponse(body, status);

const show = (section?: string) => renderPage(<AskAssistant session={session} org={org} portalName="CRM" section={section} />);
const open = () => userEvent.click(screen.getByRole('button', { name: 'Ask the assistant' }));
const question = () => screen.findByRole('textbox', { name: 'Your question' });

afterEach(() => vi.unstubAllGlobals());

describe('AskAssistant', () => {
  it('is not there without the AI portal, and not in the AI portal itself', () => {
    const at = (s: Session, o: typeof org) => renderPage(<AskAssistant session={s} org={o} portalName="CRM" />).container;
    expect(at(session, { ...org, portals: ['crm'] })).toBeEmptyDOMElement();
    expect(at(base, org)).toBeEmptyDOMElement();
    expect(at({ ...session, portal: { id: 'ai', name: 'AI' } }, org)).toBeEmptyDOMElement();
  });

  it('sends the question with the records the person may see, and shows the answer when it is there', async () => {
    const records = Array.from({ length: 7 }, (_, i) => hit(`d${i}`, `Pune deal ${i}`));
    const { sent, fetcher } = server({
      start: [says(start())], questions: [says({ chat: 'c 1' }, 201)],
      'chats/c%201': [says(chat([message({ status: 'thinking', answer: '' })])), says(chat([message({ doubt: 'One date is not backed up.', sources: [{ id: 'a', title: 'Deals guide' }] })]))],
    }, records);
    show('Deals');
    await open();
    expect(await screen.findByText('Hello, ask me.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Dash' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask' })).toBeDisabled();

    await userEvent.type(await question(), '{Enter}');
    expect(sent('questions')).toHaveLength(0);
    await userEvent.type(await question(), 'Who owns the Pune deal?{Shift>}{Enter}{/Shift}{Enter}');
    expect(await screen.findByText('Working on it…')).toBeInTheDocument();
    expect(sent('questions')[0]).toMatchObject({ question: 'Who owns the Pune deal?', chat: '', page: 'CRM › Deals', records: expect.arrayContaining([{ portal: 'CRM', module: 'Deals', title: 'Pune deal 0', facts: ['Owner: Meera'] }]) as unknown });
    expect(fetcher.mock.calls.find(([url]) => url === `${API}questions`)![1]).toMatchObject({ credentials: 'include', headers: { 'x-portal-request': '1' } });

    expect(await screen.findByText('Meera.', undefined, { timeout: 4000 })).toBeInTheDocument();
    expect(screen.getByText('One date is not backed up.')).toBeInTheDocument();
    expect(screen.getByText('From: Deals guide')).toBeInTheDocument();
    const found = screen.getByRole('region', { name: 'Records found for this question' });
    expect(within(found).getAllByRole('link')).toHaveLength(6);
    expect(within(found).getByRole('link', { name: 'Pune deal 0' })).toHaveAttribute('href', '/o/acme/deals?openRecord=deals%3Ad0');
    expect(screen.getByRole('link', { name: 'Open in the AI portal' })).toHaveAttribute('href', 'https://ai.dashapp.cloud/o/acme/assistant?chat=c%201');

    // Closed and opened again, the chat is still there; a new one starts empty.
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await open();
    expect(await screen.findByText('Meera.')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: 'New chat' }));
    expect(await screen.findByText('Hello, ask me.')).toBeInTheDocument();
  });

  it('asks before a change is made, and can stop an answer', async () => {
    const action = { id: 'x1', message: 'm1', label: 'Add a prompt', summary: 'Add "Hi"', details: [{ label: 'Prompt', value: 'Say hi' }], status: 'pending', result: '' };
    const { sent } = server({
      start: [says(start())], questions: [says({ chat: 'c 1' })], 'actions/x1/decide': [says({})], 'questions/m2/stop': [says({})],
      'chats/c%201': [
        says(chat([message()], [action, { ...action, id: 'x2' }])), says(chat([message()], [{ ...action, status: 'done', result: 'The prompt is in the library.' }])),
        says(chat([message({ id: 'm2', status: 'thinking' })])), says(chat([message({ id: 'm2', status: 'stopped', answer: '' })])),
      ],
    });
    show();
    await open();
    await userEvent.type(await question(), 'the{Enter}');
    await userEvent.click((await screen.findAllByRole('button', { name: 'Yes, do it' }))[0]!);
    expect(await screen.findByText('The prompt is in the library.')).toBeInTheDocument();
    expect(sent('actions/x1/decide')).toEqual([{ approve: true }]);
    expect(sent('questions')[0]).toMatchObject({ page: 'CRM', records: [] });

    await userEvent.type(await question(), 'the{Enter}');
    await userEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    expect(await screen.findByText('No answer.')).toBeInTheDocument();
    expect(sent('questions/m2/stop')).toEqual([{}]);
  });

  it('says no to a change', async () => {
    const action = { id: 'x1', message: 'm1', label: 'Add a prompt', summary: 'Add "Hi"', details: [], status: 'pending', result: '' };
    const { sent } = server({ start: [says(start())], questions: [says({ chat: 'c 1' })], 'actions/x1/decide': [says({})], 'chats/c%201': [says(chat([message()], [action]))] });
    show();
    await open();
    await userEvent.type(await question(), 'the{Enter}');
    await userEvent.click(await screen.findByRole('button', { name: 'No' }));
    await waitFor(() => expect(sent('actions/x1/decide')).toEqual([{ approve: false }]));
  });

  it('says what stopped a question, and leads to the allowance when it is a limit', async () => {
    server({ start: [says(start())], questions: [says({ error: 'Your AI allowance is used up.', limit: { scope: 'person' } }, 429), () => new Response('<html>', { status: 502 })] });
    show();
    await open();
    await userEvent.type(await question(), 'the{Enter}');
    expect(await screen.findByText('Your AI allowance is used up.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'My AI usage' })).toHaveAttribute('href', 'https://ai.dashapp.cloud/o/acme/limits');
    expect(await question()).toHaveValue('the');
    await userEvent.type(await question(), '{Enter}');
    expect(await screen.findByText('Request failed (502)')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'My AI usage' })).not.toBeInTheDocument();
  });

  it('says when the assistant is closed for this person', async () => {
    server({ start: [says(start({ shut: 'The assistant is switched off.' }))] });
    show();
    await open();
    expect(await screen.findByText('The assistant is switched off.')).toBeInTheDocument();
    expect(await question()).toBeDisabled();
  });

  it('leaves a chat alone that is read after it was closed', async () => {
    let come!: (r: Response) => void;
    server({ start: [says(start())], questions: [says({ chat: 'c 1' })], 'chats/c%201': [() => new Promise<Response>((resolve) => { come = resolve; }), says(chat([message({ answer: 'Read later.' })]))] });
    show();
    await open();
    await userEvent.type(await question(), 'the{Enter}');
    await waitFor(() => expect(come).toBeDefined());
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    come(jsonResponse(chat([message({ answer: 'Read before.' })])));
    await open();
    expect(await screen.findByText('Read later.')).toBeInTheDocument();
    expect(screen.queryByText('Read before.')).not.toBeInTheDocument();
  });

  it('forgets an answer that comes after it was closed', async () => {
    let come!: (r: Response) => void;
    server({ start: [() => new Promise<Response>((resolve) => { come = resolve; })] });
    show();
    await open();
    await userEvent.click(await screen.findByRole('button', { name: 'Close' }));
    come(jsonResponse(start()));
    await open();
    expect(await screen.findByRole('heading', { name: 'Assistant' })).toBeInTheDocument();
  });
});
