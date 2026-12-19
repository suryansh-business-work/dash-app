import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import { AskAiPanel, ContextPanel, MAX_QUESTION, NewConversation } from './AskAi.tsx';
import type { AiAction, AiMessage } from './tabsApi.ts';

vi.setConfig({ testTimeout: 30_000 });

const L = `${CRM}/leads/l1`;
let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => { window.removeEventListener('dashapp:notify', onToast); vi.unstubAllGlobals(); });
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

const context = { leadName: 'Blue Cafe', leadType: 'business', tokens: 50, bytes: 1024, sources: 1, stats: [{ key: 'web', label: 'Website', rows: 0, available: 0, chars: 0, trimmed: false }] };
const action = (over: Partial<AiAction>): AiAction => ({ id: 'x1', type: 'CREATE_REMINDER', status: 'PROPOSED', payload: {}, resultMessage: null, ...over });
const reply = (actions: AiAction[]): AiMessage => ({ id: 'a1', role: 'ASSISTANT', content: 'Here is a plan.', actions, createdAt: '2026-12-12T10:00:00Z' });
const asked: AiMessage = { id: 'q0', role: 'USER', content: 'What now?', actions: [], createdAt: '2026-12-12T09:00:00Z' };
const thread = (actions: AiAction[]) => ({ lead: 'l1', messages: [asked, reply(actions)] });

function panel(onChanged?: () => void, onEmailDraft = vi.fn()) {
  renderPage(<AskAiPanel leadId="l1" leadName="Blue Cafe" onEmailDraft={onEmailDraft} onChanged={onChanged} />, { session: member, definition });
  return onEmailDraft;
}

describe('Ask AI proposals', () => {
  it('edits a proposed reminder before creating it, and applies a reminder change', async () => {
    const create = action({ payload: { title: 'Call Asha', dueAt: '2026-12-20T04:30:00Z', notes: 'Ask about pricing' } });
    const change = action({ id: 'x2', type: 'UPDATE_REMINDER', payload: { reminderId: 'r1', title: 'Call Asha', notes: 'Moved', status: 'pending' } });
    const api = mockApi({
      [`GET ${L}/ai`]: thread([create, change]),
      [`GET ${L}/ai/context`]: context,
      [`POST ${CRM}/reminders`]: {},
      [`PUT ${CRM}/reminders/r1`]: {},
      [`POST ${L}/ai/a1/actions/x1`]: { ...create, status: 'DONE', resultMessage: 'Reminder created.' },
      [`POST ${L}/ai/a1/actions/x2`]: { ...change, status: 'DONE', resultMessage: 'Reminder updated.' },
    });
    const changed = vi.fn();
    panel(changed);
    expect(await screen.findByText('Here is a plan.')).toBeInTheDocument();
    expect(screen.getByText('Website: 0')).toBeInTheDocument();
    expect(screen.getByText('Ask about pricing')).toBeInTheDocument();
    expect(screen.getByText('Status: pending')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Edit first' }));
    let dialog = await screen.findByRole('dialog', { name: 'Create reminder' });
    expect(within(dialog).getByLabelText(/^Title/)).toHaveValue('Call Asha');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Edit first' }));
    dialog = await screen.findByRole('dialog', { name: 'Create reminder' });
    fireEvent.change(within(dialog).getByLabelText(/^Title/), { target: { value: 'Call Asha today' } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`POST ${CRM}/reminders`)).toHaveLength(1));
    expect(api.to(`POST ${CRM}/reminders`)[0]!.body).toMatchObject({ title: 'Call Asha today', notes: 'Ask about pricing', lead: 'l1' });
    await toasted('Reminder created.');
    expect(changed).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await userEvent.click(await screen.findByRole('button', { name: 'Apply change' }));
    await waitFor(() => expect(api.to(`PUT ${CRM}/reminders/r1`)).toHaveLength(1));
    expect(api.to(`PUT ${CRM}/reminders/r1`)[0]!.body).toEqual({ title: 'Call Asha', notes: 'Moved', status: 'pending' });
    await toasted('Reminder updated.');
    expect(changed).toHaveBeenCalledTimes(2);
    expect(await screen.findByText('Reminder updated.', { selector: 'span' })).toBeInTheDocument();
  });

  it('opens an empty email draft even when the action cannot be marked, and reports failures', async () => {
    const email = action({ type: 'EMAIL_DRAFT', payload: {} });
    const make = action({ id: 'x2', payload: { title: 'Ping' } });
    const change = action({ id: 'x3', type: 'UPDATE_REMINDER', payload: {} });
    const api = mockApi({
      [`GET ${L}/ai`]: thread([email, make, change]),
      [`GET ${L}/ai/context`]: context,
      [`POST ${L}/ai/a1/actions/x1`]: { status: 500, body: { error: 'Could not save.' } },
      [`POST ${CRM}/reminders`]: { status: 422, body: { error: 'Due date is required' } },
      [`PUT ${CRM}/reminders/`]: { status: 404, body: { error: 'Reminder not found.' } },
      [`POST ${L}/ai/a1/actions/x3`]: { status: 500, body: { error: 'Dismiss failed.' } },
    });
    const draft = panel();
    expect(await screen.findByText('Here is a plan.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Review and send' }));
    expect(draft).toHaveBeenCalledWith({ to: '', subject: '', body: '' });
    await waitFor(() => expect(api.to(`POST ${L}/ai/a1/actions/x1`)).toHaveLength(1));
    expect(screen.getByRole('button', { name: 'Review and send' })).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Create reminder' }));
    await toasted('Due date is required');
    expect(api.to(`POST ${CRM}/reminders`)[0]!.body).toEqual({ title: 'Ping', notes: '', lead: 'l1' });

    await userEvent.click(screen.getByRole('button', { name: 'Apply change' }));
    await toasted('Reminder not found.');

    await userEvent.click(within(screen.getByRole('group', { name: 'Reminder change' })).getByRole('button', { name: 'Dismiss' }));
    await toasted('Dismiss failed.');
  });

  it('starts an empty proposed reminder from blank fields', async () => {
    mockApi({ [`GET ${L}/ai`]: thread([action({ payload: {} })]), [`GET ${L}/ai/context`]: context });
    panel();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit first' }));
    const dialog = await screen.findByRole('dialog', { name: 'Create reminder' });
    expect(within(dialog).getByLabelText(/^Title/)).toHaveValue('');
    expect(within(dialog).getByLabelText(/^Notes/)).toHaveValue('');
  });

  it('does nothing when voice input went away before the click', async () => {
    class FakeSpeech { start = vi.fn(); }
    vi.stubGlobal('SpeechRecognition', FakeSpeech);
    mockApi({ [`GET ${L}/ai`]: { lead: 'l1', messages: [] }, [`GET ${L}/ai/context`]: context });
    panel();
    const mic = await screen.findByRole('button', { name: 'Voice input' });
    vi.stubGlobal('SpeechRecognition', undefined);
    await userEvent.click(mic);
    expect(mic).toBeEnabled();
  });

  it('shows a conversation that could not be loaded', async () => {
    mockApi({ [`GET ${L}/ai`]: { status: 500, body: { error: 'The assistant is down.' } }, [`GET ${L}/ai/context`]: context });
    panel();
    expect(await screen.findByText('The assistant is down.')).toBeInTheDocument();
  });
});

describe('Ask AI composer', () => {
  it('checks the question, sends with the button and ignores Enter while thinking', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((r) => { release = r; });
    const q: AiMessage = { id: 'q1', role: 'USER', content: 'Hi', actions: [], createdAt: '2026-12-12T10:00:00Z' };
    const api = mockApi({
      [`GET ${L}/ai`]: { lead: 'l1', messages: [] },
      [`GET ${L}/ai/context`]: context,
      [`POST ${L}/ai`]: { message: reply([]), messages: [q, reply([])], context: { ...context, tokens: 99 } },
    });
    const real = globalThis.fetch;
    vi.stubGlobal('fetch', async (input: string, init?: RequestInit) => {
      if (init?.method === 'POST') await gate;
      return real(input, init);
    });
    panel();
    const box = await screen.findByLabelText('Ask about Blue Cafe…');
    fireEvent.change(box, { target: { value: '   ' } });
    fireEvent.keyDown(box, { key: 'Enter' });
    expect(await screen.findByText('A message is required')).toBeInTheDocument();

    fireEvent.change(box, { target: { value: 'x'.repeat(MAX_QUESTION + 1) } });
    expect(screen.getByText(`${MAX_QUESTION + 1} / ${MAX_QUESTION}`)).toBeInTheDocument();
    fireEvent.keyDown(box, { key: 'Enter' });
    expect(await screen.findByText(`Keep the message under ${MAX_QUESTION} characters`)).toBeInTheDocument();

    fireEvent.change(box, { target: { value: 'Hi' } });
    fireEvent.keyDown(box, { key: 'Enter', shiftKey: true });
    expect(api.to(`POST ${L}/ai`)).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Send' }));
    expect(await screen.findByRole('status')).toHaveTextContent('Thinking…');
    fireEvent.change(box, { target: { value: 'Again' } });
    fireEvent.keyDown(box, { key: 'Enter' });
    release();
    expect(await screen.findByText('Here is a plan.')).toBeInTheDocument();
    expect(screen.getByText('99 tokens · 1.0 KB from 1 sources')).toBeInTheDocument();
    expect(api.to(`POST ${L}/ai`)).toHaveLength(1);
    expect(api.to(`POST ${L}/ai`)[0]!.body).toEqual({ message: 'Hi' });
  });

  it('adds what was said to the question by voice', async () => {
    type Rec = { lang: string; onresult: ((e: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null; onend: (() => void) | null };
    const made: Rec[] = [];
    class FakeSpeech {
      lang = '';
      interimResults = true;
      onresult: Rec['onresult'] = null;
      onend: Rec['onend'] = null;
      constructor() { made.push(this); }
      start() {}
      stop() {}
    }
    vi.stubGlobal('webkitSpeechRecognition', FakeSpeech);
    mockApi({ [`GET ${L}/ai`]: { lead: 'l1', messages: [] }, [`GET ${L}/ai/context`]: context });
    panel();
    const mic = await screen.findByRole('button', { name: 'Voice input' });
    await userEvent.click(mic);
    expect(made).toHaveLength(1);
    expect(made[0]!.lang).toBe(navigator.language);
    expect(mic).toBeDisabled();
    act(() => made[0]!.onresult!({ results: [[{ transcript: 'What is' }], []] }));
    act(() => made[0]!.onend!());
    expect(screen.getByLabelText('Ask about Blue Cafe…')).toHaveValue('What is ');
    expect(mic).toBeEnabled();

    const language = vi.spyOn(Navigator.prototype, 'language', 'get').mockReturnValue('');
    vi.stubGlobal('SpeechRecognition', FakeSpeech);
    await userEvent.click(mic);
    expect(made[1]!.lang).toBe('en-IN');
    act(() => made[1]!.onresult!({ results: [[{ transcript: 'the price' }]] }));
    expect(screen.getByLabelText('Ask about Blue Cafe…')).toHaveValue('What is  the price');
    language.mockRestore();
  });

  it('shows the context as it is built', () => {
    renderPage(<ContextPanel context={{ ...context, stats: [{ key: 'notes', label: 'Notes', rows: 3, available: 3, chars: 10, trimmed: false }] }} />, { session: member, definition });
    expect(screen.getByText('Notes: 3')).toBeInTheDocument();
  });
});

describe('New conversation', () => {
  it('asks first, then clears the conversation or says why it could not', async () => {
    const api = mockApi({ [`DELETE ${L}/ai`]: { ok: true } });
    const cleared = vi.fn();
    renderPage(<NewConversation leadId="l1" onCleared={cleared} />, { session: member, definition });
    await userEvent.click(screen.getByRole('button', { name: 'New conversation' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Start a new conversation?' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(api.to(`DELETE ${L}/ai`)).toHaveLength(0);

    await userEvent.click(screen.getByRole('button', { name: 'New conversation' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Start new' }));
    await waitFor(() => expect(cleared).toHaveBeenCalledTimes(1));
    expect(api.to(`DELETE ${L}/ai`)).toHaveLength(1);

    api.set(`DELETE ${L}/ai`, { status: 500, body: { error: 'Could not clear.' } });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(await screen.findByRole('button', { name: 'New conversation' }));
    await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Start new' }));
    await toasted('Could not clear.');
    expect(cleared).toHaveBeenCalledTimes(1);
  });
});
