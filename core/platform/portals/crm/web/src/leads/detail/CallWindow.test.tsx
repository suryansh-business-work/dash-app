import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick } from '../../fixtures.ts';
import type { CallConnection, CallSetup, CommLog } from './api.ts';
import { CallProvider, useCall, type CallTarget } from './CallWindow.tsx';

vi.setConfig({ testTimeout: 30_000 });

let toasts: string[] = [];
const onToast = (e: Event) => toasts.push((e as CustomEvent<{ message: string }>).detail.message);
beforeEach(() => { toasts = []; sessionStorage.clear(); window.addEventListener('dashapp:notify', onToast); });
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
  id: 'k1', type: 'CALL', direction: 'OUTBOUND', lead: 'l1', providerName: 'Integrations', contactName: '', contactValue: '+91 98765 43210', subject: '', body: '',
  status: 'IN_PROGRESS', errorMessage: '', record: null, recordingUrl: '', transcript: '', transcriptStatus: 'NONE', transcriptSegments: [], summary,
  fromNumber: null, callProvider: 'DEFAULT', costAmount: null, costCurrency: null, billedSeconds: null, hangupCause: null, muted: false, onHold: false, ended: false, live: true,
  createdBy: 'sam@acme.com', createdAt: new Date().toISOString(), updatedAt: null, ...over,
});
const connection = (over: Partial<CallConnection> = {}): CallConnection => ({ id: 'c1', name: 'Main line', provider: 'Vobiz', from: '+91 80000 00000', recording: true, isDefault: true, ...over });
const setup = (over: Partial<CallSetup> = {}): CallSetup => ({
  configured: true, provider: 'DEFAULT', fromNumber: null, agentNumber: '+91 90000 00000', recordingEnabled: false, liveTranscription: false, note: 'Your phone rings first.',
  providers: [], ...over,
});
const target: CallTarget = { leadId: 'l1', leadName: 'Blue Cafe', to: '+91 98765 43210', numbers: ['+91 98765 43210', '+91 91111 11111'] };

function Opener() {
  const call = useCall();
  return (
    <>
      <button type="button" onClick={() => call.open(target)}>Open call</button>
      <span>Current: {call.current?.leadName ?? 'none'}</span>
    </>
  );
}

function start(routes: Record<string, unknown>) {
  const api = mockApi({ [`GET ${CRM}/calls/active`]: { call: null }, [`GET ${CRM}/calls/connections`]: { connections: [], reason: 'Integrations did not answer.' }, ...routes });
  renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
  return api;
}

describe('useCall', () => {
  it('does nothing outside a call provider', async () => {
    renderPage(<Opener />, { session: member, definition });
    await userEvent.click(screen.getByRole('button', { name: 'Open call' }));
    expect(screen.getByText('Current: none')).toBeInTheDocument();
    expect(screen.queryByText(/^Call · /)).not.toBeInTheDocument();
  });
});

describe('call setup', () => {
  it('offers the call connections, warns when calls are off and edits the numbers', async () => {
    start({
      [`GET ${CRM}/calls/setup`]: setup({ configured: false, agentNumber: null }),
      [`GET ${CRM}/calls/connections`]: { connections: [connection(), connection({ id: 'c2', name: 'Second', provider: 'Exotel', from: '', recording: false, isDefault: false })], reason: null },
    });
    await userEvent.click(screen.getByRole('button', { name: 'Open call' }));
    expect(await screen.findByText('Calls are not set up for this organization. Add a call connection in Integrations.')).toBeInTheDocument();
    expect(screen.getByText('Current: Blue Cafe')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByLabelText('Call from')).toHaveValue('+91 80000 00000'));
    expect(screen.getByText('Recording on')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Start Call' })).toBeDisabled();

    await pick('Call through', 'Second (Exotel)');
    expect(screen.getByLabelText('Call from')).toHaveValue('The number of the call connection');
    expect(screen.getByText('Recording off')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Your phone'), { target: { value: '+91 92222 22222' } });
    expect(screen.getByLabelText('Your phone')).toHaveValue('+91 92222 22222');
    await userEvent.click(screen.getByLabelText('Call to'));
    await userEvent.click(await screen.findByRole('option', { name: '+91 91111 11111' }));
    expect(screen.getByLabelText('Call to')).toHaveValue('+91 91111 11111');
  });

  it('calls through the default connection when Integrations does not answer, and needs a phone to ring', async () => {
    const api = start({ [`GET ${CRM}/calls/setup`]: setup({ agentNumber: null }), [`POST ${CRM}/calls`]: { log: log() } });
    await userEvent.click(screen.getByRole('button', { name: 'Open call' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Start Call' }));
    expect(await screen.findByText('Add the phone that should ring for you.')).toBeInTheDocument();
    expect(screen.queryByText(/^Recording/)).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Your phone'), { target: { value: '+91 92222 22222' } });
    await userEvent.click(screen.getByRole('button', { name: 'Start Call' }));
    expect(await screen.findByText('In call')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/calls`)[0]!.body).toMatchObject({ connection: '', agentPhone: '+91 92222 22222' });
  });

  it('shows a setup that could not be loaded', async () => {
    start({ [`GET ${CRM}/calls/setup`]: { status: 500, body: { error: 'Calls are down.' } } });
    await userEvent.click(screen.getByRole('button', { name: 'Open call' }));
    expect(await screen.findByText('Calls are down.')).toBeInTheDocument();
  });

  it('shows why a call could not start', async () => {
    start({ [`GET ${CRM}/calls/setup`]: setup(), [`POST ${CRM}/calls`]: { status: 422, body: { error: 'Enter a valid number' } } });
    await userEvent.click(screen.getByRole('button', { name: 'Open call' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Start Call' }));
    expect(await screen.findByText('Enter a valid number')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Start Call' })).toBeEnabled();
  });
});

describe('a live call', () => {
  it('follows the stream, ticks the clock, refuses a second call and shows a failed end', async () => {
    vi.stubGlobal('EventSource', FakeStream);
    FakeStream.all = [];
    const api = start({
      [`GET ${CRM}/calls/setup`]: setup(),
      [`POST ${CRM}/calls`]: { log: log({ status: 'DIALING' }), call: record({}, { id: 'c1' }) },
      [`GET ${CRM}/calls/k1`]: log({ status: 'RINGING' }),
      [`POST ${CRM}/calls/k1/control`]: { status: 500, body: { error: 'Could not end the call.' } },
    });
    await userEvent.click(screen.getByRole('button', { name: 'Open call' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Start Call' }));
    expect(await screen.findByText('DIALING')).toBeInTheDocument();
    expect(screen.getByText('+91 98765 43210')).toBeInTheDocument();
    expect(screen.getByText('Mute and hold are on your phone.')).toBeInTheDocument();
    expect(screen.getByText('Since the call was started')).toBeInTheDocument();
    const duration = screen.getByLabelText('Duration');
    const first = duration.textContent;
    await waitFor(() => expect(duration.textContent).not.toBe(first), { timeout: 3000 });

    const stream = FakeStream.all.find((s) => s.url.endsWith('/live'))!;
    act(() => stream.send('crm.call', { log: 'other' }));
    act(() => stream.send('crm.comms', { log: 'other' }));
    act(() => stream.send('crm.call', null));
    expect(api.to(`GET ${CRM}/calls/k1`)).toHaveLength(0);
    act(() => stream.send('crm.call', { log: 'k1' }));
    expect(await screen.findByText('Ringing…')).toBeInTheDocument();
    api.set(`GET ${CRM}/calls/k1`, log({ status: 'IN_PROGRESS' }));
    act(() => stream.send('crm.comms', { log: 'k1' }));
    expect(await screen.findByText('In call')).toBeInTheDocument();
    api.set(`GET ${CRM}/calls/k1`, { status: 500, body: { error: 'Gone' } });
    act(() => stream.send('crm.comms', { log: 'k1' }));
    await waitFor(() => expect(api.to(`GET ${CRM}/calls/k1`)).toHaveLength(3));
    expect(screen.getByText('In call')).toBeInTheDocument();

    act(() => { stream.readyState = 2; stream.onerror?.(); });
    expect(await screen.findByText('Live updates are reconnecting. The call status is still being checked.')).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: 'Open call' }));
    await toasted('Finish your current call before starting another.');

    api.set(`GET ${CRM}/calls/k1`, log({ status: 'FAILED', live: false, ended: true, errorMessage: 'Carrier rejected the call', updatedAt: new Date().toISOString() }));
    await userEvent.click(screen.getByRole('button', { name: 'End call' }));
    await toasted('Could not end the call.');
    expect(await screen.findByText('Carrier rejected the call')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Call again' })).toBeInTheDocument();
    expect(screen.queryByText('Live updates are reconnecting. The call status is still being checked.')).not.toBeInTheDocument();
  });

  it('says who rings, counts the talk, and says when the line could not be hung up', async () => {
    const at = (ms: number) => new Date(Date.now() - ms).toISOString();
    const api = start({
      [`GET ${CRM}/calls/active`]: { call: log({ status: 'INITIATED', phase: 'AGENT_RINGING', createdAt: at(600_000) }) },
      [`GET ${CRM}/calls/k1`]: log({ status: 'INITIATED', phase: 'TALKING', createdAt: at(600_000), answeredAt: at(5000) }),
      [`POST ${CRM}/calls/k1/control`]: log({ status: 'COMPLETED', live: false, updatedAt: at(0), warning: 'Exotel has no way to hang up from here.' }),
    });
    expect(await screen.findByText('Your phone rings…')).toBeInTheDocument();
    expect(await screen.findByText('Talk time', {}, { timeout: 8000 })).toBeInTheDocument();
    expect(screen.getByLabelText('Duration')).toHaveTextContent(/^0:/);
    await userEvent.click(screen.getByRole('button', { name: 'End call' }));
    expect(await screen.findByText(/hang up on your phone\. Exotel has no way/)).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/calls/k1/control`)).toHaveLength(1);
  });

  it('comes back after a reload with a damaged saved target, named after the number', async () => {
    sessionStorage.setItem('crm.callTarget', '{not json');
    mockApi({ [`GET ${CRM}/calls/active`]: { call: log({ contactName: '' }) } });
    renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
    expect(await screen.findByText('Call · +91 98765 43210')).toBeInTheDocument();
  });

  it('uses the saved target for the same lead, and opens a closed window without asking', async () => {
    sessionStorage.setItem('crm.callTarget', JSON.stringify({ ...target, leadName: 'Blue Cafe (saved)' }));
    mockApi({ [`GET ${CRM}/calls/active`]: { call: log({ live: false, status: 'COMPLETED', updatedAt: new Date().toISOString() }) } });
    renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
    expect(await screen.findByText('Call · Blue Cafe (saved)')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByText(/^Call · /)).not.toBeInTheDocument());
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(sessionStorage.getItem('crm.callTarget')).toBeNull();
  });

  it('names a call that comes back without a saved target after its contact', async () => {
    mockApi({ [`GET ${CRM}/calls/active`]: { call: log({ contactName: 'Asha' }) } });
    renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
    expect(await screen.findByText('Call · Asha')).toBeInTheDocument();
  });

  it('searches the live transcript', async () => {
    const lines = [{ seq: 1, speaker: 'AGENT', text: 'Hello, this is Sam' }, { seq: 2, speaker: 'LEAD', text: 'Hi, who is calling?' }];
    mockApi({ [`GET ${CRM}/calls/active`]: { call: log({ transcriptSegments: lines }) } });
    renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
    const transcript = await screen.findByRole('log', { name: 'Live transcript' });
    expect(within(transcript).getByText('You:')).toBeInTheDocument();
    expect(within(transcript).getByText('Lead:')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Search the transcript'), { target: { value: '  WHO ' } });
    expect(within(transcript).getByText(/who is calling/)).toBeInTheDocument();
    expect(within(transcript).queryByText(/this is Sam/)).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Search the transcript'), { target: { value: 'invoice' } });
    expect(within(transcript).getByText('No line matches “invoice”.')).toBeInTheDocument();
  });

  it('copes with a call that has no transcript lines at all', async () => {
    mockApi({ [`GET ${CRM}/calls/active`]: { call: log({ transcriptSegments: undefined }) } });
    const first = renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
    expect(await screen.findByText('The transcript shows here as the call goes on.')).toBeInTheDocument();
    first.unmount();
    mockApi({ [`GET ${CRM}/calls/active`]: { call: log({ transcriptSegments: undefined, live: false, status: 'COMPLETED', talkSeconds: 95, updatedAt: new Date().toISOString() }) } });
    renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
    expect(await screen.findByRole('button', { name: 'Call again' })).toBeInTheDocument();
    // The carrier said how long they talked.
    expect(screen.getByLabelText('Duration')).toHaveTextContent('1:35');
    expect(screen.getByText('Talk time')).toBeInTheDocument();
    expect(screen.queryByRole('log', { name: 'Live transcript' })).not.toBeInTheDocument();
  });

  it('stays quiet when the active call cannot be checked', async () => {
    mockApi({ [`GET ${CRM}/calls/active`]: { status: 500, body: { error: 'Down' } } });
    renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
    await waitFor(() => expect(screen.getByText('Current: none')).toBeInTheDocument());
    expect(screen.queryByText(/^Call · /)).not.toBeInTheDocument();
    expect(within(document.body).queryByRole('alert')).not.toBeInTheDocument();
  });
});
