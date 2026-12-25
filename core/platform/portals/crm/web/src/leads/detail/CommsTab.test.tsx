import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member } from '../../fixtures.ts';
import type { CommLog } from './api.ts';
import { CommRow, CommsTab, costText } from './CommsTab.tsx';

vi.setConfig({ testTimeout: 30_000 });

let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; window.addEventListener('dashapp:notify', onToast); });
afterEach(() => { window.removeEventListener('dashapp:notify', onToast); vi.unstubAllGlobals(); });
const toasted = (message: string) => waitFor(() => expect(toasts).toContain(message));

/** A stand-in for the browser's EventSource (jsdom has none). */
class FakeStream extends EventTarget {
  static all: FakeStream[] = [];
  static readonly CLOSED = 2;
  readyState = 0;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(readonly url: string) { super(); FakeStream.all.push(this); }
  close() { this.readyState = 2; }
  send(event: string, data: unknown) { this.dispatchEvent(new MessageEvent(event, { data: JSON.stringify(data) })); }
}

const summary = { status: 'NONE', text: '', keyPoints: [], sentiment: null, outcome: '', followUps: [], reminderId: null, error: '', generatedAt: null };
const log = (over: Partial<CommLog> = {}): CommLog => ({
  id: 'k1', type: 'CALL', direction: 'OUTBOUND', lead: 'l1', providerName: '', contactName: '', contactValue: '+91 98765 43210', subject: '', body: '',
  status: 'COMPLETED', errorMessage: '', record: null, recordingUrl: '', transcript: '', transcriptStatus: 'NONE', transcriptSegments: [], summary,
  fromNumber: null, callProvider: null, costAmount: null, costCurrency: null, billedSeconds: null, hangupCause: null, muted: false, onHold: false, ended: true, live: false,
  createdBy: '', createdAt: '2026-12-10T10:00:00Z', updatedAt: null, ...over,
});

function row(l: CommLog, onChanged = vi.fn()) {
  renderPage(<CommRow log={l} onChanged={onChanged} onSent={vi.fn()} />, { session: member, definition });
  return onChanged;
}

describe('cost line', () => {
  it('leaves out a missing currency', () => {
    expect(costText({ costAmount: 2, costCurrency: null })).toBe('2');
  });
});

describe('a call in the log', () => {
  it('shows its numbers, recording, cost and end, with a pending transcript', () => {
    row(log({
      providerName: '', callProvider: 'PLIVO', fromNumber: '+91 80000 00000', costAmount: 0.5, costCurrency: 'USD', billedSeconds: 60, talkSeconds: 62, hangupCause: 'NORMAL',
      recordingUrl: 'https://rec/1.mp3', transcriptStatus: 'PENDING', status: 'FAILED', errorMessage: 'Line dropped', createdBy: 'sam@acme.com',
    }));
    expect(screen.getByText('PLIVO')).toBeInTheDocument();
    expect(screen.getByText(/From \+91 80000 00000 · Cost: 0.5 USD · Talked 1:02 · Billed 60s · Ended: NORMAL/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open recording' })).toHaveAttribute('href', 'https://rec/1.mp3');
    expect(screen.getByText('Transcript pending')).toBeInTheDocument();
    expect(screen.queryByText('· No recording yet')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /transcript/i })).toHaveTextContent('Paste transcript');
    expect(screen.getByText('Line dropped')).toBeInTheDocument();
    expect(screen.getByText(/by sam@acme\.com/)).toBeInTheDocument();
    expect(screen.getByText('A summary needs the call transcript.')).toBeInTheDocument();
  });

  it('lists what the AI did while it talked', () => {
    const at = '2026-12-10T10:01:00Z';
    row(log({ mode: 'AI', steps: [
      { workflow: 'Booking', step: 'ask', what: 'ask "Which day?"', note: 'Friday', ok: true, result: '', at },
      { workflow: 'Booking', step: 'move', what: 'action set_lead_stage', note: '', ok: false, result: 'There is no such stage.', at },
    ] }));
    const items = within(screen.getByRole('list', { name: 'Steps of the call' })).getAllByRole('listitem');
    expect(items[0]).toHaveTextContent('ask "Which day?" “Friday” Booking');
    expect(items[1]).toHaveTextContent('There is no such stage.');
  });

  it('shows an email without a subject, an unknown status and no provider', () => {
    row(log({ type: 'EMAIL', contactValue: 'asha@blue.in', status: 'BOUNCED', subject: '' }));
    expect(screen.getByText('(no subject)')).toBeInTheDocument();
    expect(screen.getByText('BOUNCED')).toBeInTheDocument();
    expect(screen.getByLabelText('Email')).toBeInTheDocument();
  });

  it('shows an email they sent, to read when asked for', async () => {
    row(log({ type: 'EMAIL', direction: 'INBOUND', status: 'RECEIVED', contactName: 'Asha', contactValue: 'asha@blue.in', subject: 'Lunch', body: 'Can you do 40 lunches?', attachments: ['menu.pdf', 'map.png'], createdBy: 'incoming-mail' }));
    expect(screen.getByText('Received')).toBeInTheDocument();
    expect(screen.getByText(/^From Asha · asha@blue.in/)).toBeInTheDocument();
    expect(screen.queryByText(/incoming-mail/)).not.toBeInTheDocument();
    expect(screen.getByText('Attached, in the mailbox: menu.pdf, map.png')).toBeInTheDocument();
    expect(screen.queryByText('Can you do 40 lunches?')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Read the email' }));
    expect(screen.getByText('Can you do 40 lunches?')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Hide the email' }));
    expect(screen.queryByText('Can you do 40 lunches?')).not.toBeInTheDocument();
  });

  it('shows an email they sent without text', () => {
    row(log({ type: 'EMAIL', direction: 'INBOUND', status: 'RECEIVED' }));
    expect(screen.queryByRole('button', { name: 'Read the email' })).not.toBeInTheDocument();
    expect(screen.queryByText(/Attached/)).not.toBeInTheDocument();
  });

  it('reports a transcript that could not be asked for, and closes the paste dialog', async () => {
    mockApi({ [`POST ${CRM}/comms/k1/transcript`]: { status: 502, body: { error: 'No recording to transcribe.' } } });
    const changed = row(log());
    await userEvent.click(screen.getByRole('button', { name: 'Get transcript' }));
    await toasted('No recording to transcribe.');
    expect(changed).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: 'Paste transcript' }));
    const dialog = await screen.findByRole('dialog', { name: 'Paste transcript' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('adds a recording link to a call and shows a refused link', async () => {
    const api = mockApi({ [`PUT ${CRM}/comms/k1/recording`]: log({ recordingUrl: 'https://rec/9.mp3' }) });
    const changed = row(log());
    await userEvent.click(screen.getByRole('button', { name: 'Add recording link' }));
    const dialog = await screen.findByRole('dialog', { name: 'Add recording link' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save link' }));
    expect(await within(dialog).findByText('Enter the link of the recording.')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Recording link'), 'http://x.test/a');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save link' }));
    expect(await within(dialog).findByText('Enter a full link starting with https://')).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Recording link'));
    await userEvent.type(within(dialog).getByLabelText('Recording link'), 'https://rec/9.mp3');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save link' }));
    await waitFor(() => expect(changed).toHaveBeenCalledTimes(1));
    expect(api.to(`PUT ${CRM}/comms/k1/recording`)[0]!.body).toEqual({ url: 'https://rec/9.mp3' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: 'Add recording link' }));
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Add recording link' })).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('regenerates a ready summary and retries a failed one', async () => {
    const ready = { ...summary, status: 'READY', text: 'Keen.', sentiment: 'CONFUSED', keyPoints: [], followUps: [], outcome: '' };
    const api = mockApi({ [`POST ${CRM}/comms/k1/summary`]: log({ transcript: 'Agent: hi', summary: { ...summary, status: 'FAILED', error: '' } }) });
    const changed = row(log({ transcript: 'Agent: hi', summary: ready }));
    expect(screen.getByText('Sentiment: confused')).toBeInTheDocument();
    expect(screen.queryByText('Key points')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Regenerate' }));
    await waitFor(() => expect(changed).toHaveBeenCalledTimes(1));
    expect(api.to(`POST ${CRM}/comms/k1/summary`)[0]!.body).toEqual({ force: true });
    expect(toasts).not.toContain('Summary ready.');
  });

  it('shows a failed summary with and without a reason, and reports a failed retry', async () => {
    mockApi({ [`POST ${CRM}/comms/k1/summary`]: { status: 500, body: { error: 'The AI is busy.' } } });
    const { unmount } = renderPage(<CommRow log={log({ transcript: 'Agent: hi', summary: { ...summary, status: 'FAILED', error: 'Too short' } })} onChanged={vi.fn()} onSent={vi.fn()} />, { session: member, definition });
    expect(screen.getByText('Summary failed: Too short')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Retry summary' }));
    await toasted('The AI is busy.');
    unmount();
    row(log({ transcript: 'Agent: hi', summary: { ...summary, status: 'FAILED', error: '' } }));
    expect(screen.getByText('Summary failed')).toBeInTheDocument();
  });

  it('says it is summarising while a summary is pending', () => {
    row(log({ transcript: 'Agent: hi', summary: { ...summary, status: 'PENDING' } }));
    expect(screen.getByText('Summarising the call…')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Generate summary' })).toBeDisabled();
  });
});

describe('Communications tab', () => {
  it('reloads on live events for this lead and on a resync', async () => {
    vi.stubGlobal('EventSource', FakeStream);
    FakeStream.all = [];
    const api = mockApi({ [`GET ${CRM}/comms`]: { items: [log({ contactName: 'Asha' })], total: 1, counts: { EMAIL: 0, CALL: 1 } } });
    renderPage(<CommsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('Call to +91 98765 43210')).toBeInTheDocument();
    expect(screen.getByText(/^Asha · /)).toBeInTheDocument();
    const stream = FakeStream.all[0]!;
    const loads = () => api.to(`GET ${CRM}/comms`).length;
    await waitFor(() => expect(loads()).toBe(1));
    act(() => stream.send('crm.comms', { lead: 'l2' }));
    act(() => stream.send('crm.call', { lead: 'l2' }));
    act(() => stream.send('crm.comms', null));
    expect(loads()).toBe(1);
    act(() => stream.send('crm.comms', { lead: 'l1' }));
    await waitFor(() => expect(loads()).toBe(2));
    act(() => stream.send('crm.call', { lead: 'l1' }));
    await waitFor(() => expect(loads()).toBe(3));
    act(() => stream.send('resync', {}));
    await waitFor(() => expect(loads()).toBe(4));
  });


  it('ignores a request that fails after the filter moved on', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((r) => { release = r; });
    const api = mockApi({ [`GET ${CRM}/comms`]: { items: [], total: 0, counts: { EMAIL: 1, CALL: 0 } } });
    const real = globalThis.fetch;
    vi.stubGlobal('fetch', async (input: string, init?: RequestInit) => {
      if (input.includes('type=CALL')) { await gate; throw new Error('Too slow.'); }
      return real(input, init);
    });
    renderPage(<CommsTab leadId="l1" />, { session: member, definition });
    await userEvent.click(await screen.findByText('Call (0)'));
    await userEvent.click(screen.getByText('Email (1)'));
    release();
    await waitFor(() => expect(api.to(`GET ${CRM}/comms`).at(-1)!.query.get('type')).toBe('EMAIL'));
    await gate;
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByText('Too slow.')).not.toBeInTheDocument();
    expect(screen.getByText('No communication yet. Email or call from the actions above to start the log.')).toBeInTheDocument();
  });
  it('shows a failed first load with a retry, and a failed reload above the list', async () => {
    const api = mockApi({ [`GET ${CRM}/comms`]: () => { throw 'offline'; } });
    renderPage(<CommsTab leadId="l1" />, { session: member, definition });
    expect(await screen.findByText('offline')).toBeInTheDocument();
    api.set(`GET ${CRM}/comms`, { items: [], total: 0, counts: { EMAIL: 0, CALL: 0 } });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('All (0)')).toBeInTheDocument();

    api.set(`GET ${CRM}/comms`, { status: 500, body: { error: 'Log is down.' } });
    fireEvent.change(screen.getByLabelText('Search calls and emails'), { target: { value: 'x' } });
    expect(await screen.findByText('Log is down.')).toBeInTheDocument();
    expect(screen.getByText('All (0)')).toBeInTheDocument();
    api.set(`GET ${CRM}/comms`, { items: [], total: 0, counts: { EMAIL: 2, CALL: 0 } });
    await userEvent.click(screen.getByText('Email (0)'));
    expect(await screen.findByText('Email (2)')).toBeInTheDocument();
    expect(screen.queryByText('Log is down.')).not.toBeInTheDocument();
    expect(api.to(`GET ${CRM}/comms`).at(-1)!.query.get('type')).toBe('EMAIL');
  });
});

describe('an email conversation', () => {
  const at = `${CRM}/comms/k1/conversation`;
  const first = log({ type: 'EMAIL', status: 'SENT', contactValue: 'asha@blue.in', subject: 'Lunch', body: 'Forty?<br/>Or fifty', cc: 'boss@blue.in', attachments: ['menu.pdf'] });
  const back = log({ id: 'k2', type: 'EMAIL', direction: 'INBOUND', contactValue: 'asha@blue.in', subject: 'Re: Lunch', body: 'Forty please', attachments: ['map.png'] });

  it('shows every email and answers in it', async () => {
    const api = mockApi({ [`GET ${at}`]: { status: 500, body: { error: 'Try later.' } }, [`POST ${CRM}/leads/l1/email`]: { status: 400, body: { error: 'This lead asked not to be contacted.' } } });
    const onSent = vi.fn();
    renderPage(<CommRow log={{ ...first, subject: '' }} onChanged={vi.fn()} onSent={onSent} />, { session: member, definition });
    const open = () => userEvent.click(screen.getByRole('button', { name: 'Conversation and answer' }));
    await open();
    expect(await screen.findByText('Try later.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    api.set(`GET ${at}`, { subject: 'Lunch', to: 'asha@blue.in', contactName: 'Asha', cc: 'boss@blue.in', messages: [first, back, { ...back, id: 'k3', contactName: 'Asha', attachments: undefined }] });
    await open();
    const mails = within(await screen.findByRole('list', { name: 'Emails' })).getAllByRole('listitem');
    expect(mails[0]).toHaveTextContent(/You to asha@blue.in.*Copy to boss@blue.in.*Forty\?.*Or fifty.*Attached: menu.pdf/);
    expect(mails[1]).toHaveTextContent(/asha@blue.in.*Forty please.*Attached, in the mailbox: map.png/);
    const cc = screen.getByLabelText('Copy to (optional)');
    expect(cc).toHaveValue('boss@blue.in');
    await userEvent.type(cc, ', nobody');
    api.set(`POST ${CRM}/leads/l1/draft`, { message: 'Done' });
    await userEvent.click(screen.getByRole('button', { name: 'Write with AI' }));
    await waitFor(() => expect(screen.getByLabelText('Message')).toHaveValue('Done'));
    expect(api.to(`POST ${CRM}/leads/l1/draft`)[0]?.body).toEqual({ channel: 'email', goal: '', answers: 'k1' });
    await userEvent.click(screen.getByRole('button', { name: 'Send the answer' }));
    expect(await screen.findByText('Enter email addresses separated by commas')).toBeInTheDocument();
    await userEvent.clear(cc);
    await userEvent.click(screen.getByRole('button', { name: 'Send the answer' }));
    await toasted('This lead asked not to be contacted.');
    api.set(`POST ${CRM}/leads/l1/email`, { ok: true, message: 'Email to asha@blue.in queued.', log: first });
    await userEvent.click(screen.getByRole('button', { name: 'Send the answer' }));
    await waitFor(() => expect(onSent).toHaveBeenCalled());
    expect(api.to(`POST ${CRM}/leads/l1/email`).at(-1)!.body).toEqual({ to: 'asha@blue.in', contactName: 'Asha', cc: '', mode: 'text', subject: '', body: 'Done', files: [], answers: 'k1' });
  });
});
