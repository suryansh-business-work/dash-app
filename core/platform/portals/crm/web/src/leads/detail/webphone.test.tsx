import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CRM, definition, member, pick } from '../../fixtures.ts';
import type { CommLog } from './api.ts';
import { CallProvider, useCall } from './CallWindow.tsx';
import { dial, hangUp, outcomeOf, phoneState, pressKey, settled, signIn, signOut, toggleHold, toggleMute } from './webphone.ts';

vi.setConfig({ testTimeout: 30_000 });

type Handler = (e?: unknown) => void;
class Emitter {
  handlers: Record<string, Handler[]> = {};
  on(name: string, h: Handler) { (this.handlers[name] ??= []).push(h); }
  emit(name: string, e?: unknown) { act(() => this.handlers[name]?.forEach((h) => h(e))); }
}
class FakeSession extends Emitter {
  connection = new EventTarget();
  mute = vi.fn();
  unmute = vi.fn();
  sendDTMF = vi.fn();
  hold = vi.fn((_: object, done: () => void) => { done(); return true; });
  unhold = vi.fn((_: object, done: () => void) => { done(); return true; });
  terminate = vi.fn(() => this.emit('ended'));
}
class FakeAgent extends Emitter {
  static last: FakeAgent;
  static answers: 'registered' | 'registrationFailed' | '' = 'registered';
  static refuses = false;
  headers: string[] = [];
  session = new FakeSession();
  stop = vi.fn();
  call = vi.fn((_to: string, _options: unknown) => { if (FakeAgent.refuses) throw new Error('Invalid target'); return this.session; });
  constructor(readonly config: { uri: string }) { super(); FakeAgent.last = this; }
  registrator() { return { setExtraHeaders: (h: string[]) => { this.headers = h; } }; }
  start() { if (FakeAgent.answers) queueMicrotask(() => this.emit(FakeAgent.answers, { cause: 'Rejected' })); }
}
vi.mock('vobiz-jssip', () => ({ UA: class extends FakeAgent {}, WebSocketInterface: class { constructor(readonly url: string) {} } }));

const TOKEN = `GET ${CRM}/calls/browser/token`;
const PRESENCE = `POST ${CRM}/calls/browser/presence`;
const EVENT = `POST ${CRM}/calls/k1/browser`;
const token = (over: object = {}) => ({ available: true, token: 'jwt', identity: 'ab_MA1', expiresAt: new Date(Date.now() + 4 * 3_600_000).toISOString(), callerId: '', reason: null, ...over });
const routes = (over: Record<string, unknown> = {}) => ({ [TOKEN]: token(), [PRESENCE]: {}, [EVENT]: {}, ...over });
const reported = (api: ReturnType<typeof mockApi>) => api.to(EVENT).map((c) => (c.body as { status: string }).status);

beforeEach(() => { sessionStorage.clear(); FakeAgent.answers = 'registered'; FakeAgent.refuses = false; });
afterEach(() => { act(() => signOut()); vi.useRealTimers(); vi.unstubAllGlobals(); });

describe('signing in', () => {
  it('uses the token of Integrations, tells that the browser is ready, and stays signed in', async () => {
    const api = mockApi(routes());
    await signIn('acme');
    expect(FakeAgent.last.config.uri).toBe('ab_MA1@registrar.vobiz.ai');
    expect(FakeAgent.last.headers).toEqual(['X-Vobiz-Jwt: jwt']);
    await waitFor(() => expect(api.to(PRESENCE)[0]!.body).toEqual({ registered: true, error: '' }));
    await signIn('acme');
    expect(api.to(TOKEN)).toHaveLength(1);
    // The line drops and comes back by itself.
    FakeAgent.last.emit('unregistered');
    expect(phoneState().signedIn).toBe(false);
    FakeAgent.last.emit('registered');
    expect(phoneState().signedIn).toBe(true);
    FakeAgent.last.emit('registrationFailed', { cause: 'Rejected' });
    expect(FakeAgent.last.stop).not.toHaveBeenCalled();
    // What a phone that was put aside still says does not count.
    const old = FakeAgent.last;
    await signIn('acme');
    old.emit('unregistered');
    expect(phoneState().signedIn).toBe(true);
  });

  it('keeps telling that the browser is there', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = mockApi(routes({ [PRESENCE]: { status: 500, body: { error: 'Down' } } }));
    await signIn('acme');
    await vi.advanceTimersByTimeAsync(5 * 60_000 + 10);
    expect(api.to(PRESENCE).length).toBeGreaterThan(1);
  });

  it('says why it cannot', async () => {
    mockApi(routes({ [TOKEN]: token({ available: false, reason: 'Calling is not switched on for you.' }) }));
    await expect(signIn('acme')).rejects.toThrow('Calling is not switched on for you.');
    mockApi(routes({ [TOKEN]: token({ available: false }) }));
    await expect(signIn('acme')).rejects.toThrow('Calling from the browser is not available.');
    mockApi(routes());
    FakeAgent.answers = 'registrationFailed';
    await expect(signIn('acme')).rejects.toThrow('refused the sign-in: Rejected');
    FakeAgent.answers = '';
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const late = expect(signIn('acme')).rejects.toThrow('did not answer');
    await vi.advanceTimersByTimeAsync(16_000);
    await late;
  });
});

describe('a call', () => {
  it('names how a call that did not come about ended', () => {
    expect(outcomeOf('Busy', false)).toBe('BUSY');
    expect(outcomeOf('Canceled', true)).toBe('NO_ANSWER');
    expect(outcomeOf('Rejected', false)).toBe('NO_ANSWER');
    expect(outcomeOf('Connection Error', true)).toBe('FAILED');
  });

  it('does nothing without a call', () => {
    toggleMute();
    toggleHold();
    pressKey('1');
    expect(hangUp('k1')).toBe(false);
    expect(phoneState().call).toBeNull();
  });

  it('plays the other side, and reports a refusal and a microphone that is blocked', async () => {
    const api = mockApi(routes());
    await signIn('acme');
    dial('acme', 'k1', '919876543210');
    await expect(signIn('acme')).resolves.toBeUndefined();
    const { session } = FakeAgent.last;
    const stream = { id: 's' };
    vi.stubGlobal('MediaStream', class { constructor(readonly tracks: unknown[]) {} });
    session.connection.dispatchEvent(Object.assign(new Event('track'), { streams: [stream], track: 't' }));
    const audio = document.querySelector<HTMLAudioElement>('audio[data-webphone]')!;
    expect(audio.srcObject).toBe(stream);
    session.connection.dispatchEvent(Object.assign(new Event('track'), { streams: [], track: 't' }));
    expect(audio.srcObject).toMatchObject({ tracks: ['t'] });
    session.emit('failed', { cause: 'User Denied Media Access', originator: 'local' });
    await settled();
    expect(api.to(EVENT).at(-1)!.body).toEqual({ status: 'FAILED', error: expect.stringContaining('microphone') });

    dial('acme', 'k1', '919876543210');
    session.emit('failed', { cause: 'Connection Error', originator: 'local' });
    session.emit('muted');
    FakeAgent.refuses = true;
    dial('acme', 'k1', 'x');
    await settled();
    expect(api.to(EVENT).at(-1)!.body).toEqual({ status: 'FAILED', error: 'Invalid target' });
    expect(phoneState().call).toBeNull();
  });

  it('goes on when the server is away, and hears nothing more of a call that is over', async () => {
    const api = mockApi(routes({ [EVENT]: { status: 500, body: { error: 'Down' } } }));
    await signIn('acme');
    // The provider confirms the sign-in every two minutes.
    FakeAgent.last.emit('registered');
    dial('acme', 'k1', '919876543210');
    const { session } = FakeAgent.last;
    session.emit('failed', { cause: 'Busy', originator: 'remote' });
    session.emit('accepted');
    await settled();
    expect(phoneState().call).toBeNull();
    expect(api.to(PRESENCE)).toHaveLength(1);
    expect(api.to(EVENT)[0]!.body).toEqual({ status: 'BUSY', error: '' });
  });

  it('keeps a call when its token runs out, and refuses to sign in anew during it', async () => {
    mockApi(routes({ [TOKEN]: token({ expiresAt: new Date(Date.now() + 60_000).toISOString() }) }));
    await signIn('acme');
    dial('acme', 'k1', '919876543210');
    await expect(signIn('acme')).rejects.toThrow('Finish your current call');
    // Another change is on its way: the library says no, and hold stays as it was.
    FakeAgent.last.session.hold.mockImplementation(() => false);
    toggleHold();
    expect(phoneState().call).toMatchObject({ held: false, holding: false });
    FakeAgent.last.session.hold.mockImplementation(() => true);
    toggleHold();
    toggleHold();
    expect(FakeAgent.last.session.hold).toHaveBeenCalledTimes(2);
  });
});

const summary = { status: 'NONE', text: '', keyPoints: [], sentiment: null, outcome: '', followUps: [], reminderId: null, error: '', generatedAt: null };
const log = (over: Partial<CommLog> = {}) => ({
  ...{ id: 'k1', type: 'CALL', direction: 'OUTBOUND', mode: 'BROWSER', lead: 'l1', contactName: 'Asha', contactValue: '+91 98765 43210', status: 'INITIATED', errorMessage: '', transcriptSegments: [], summary, live: true },
  createdAt: new Date().toISOString(), updatedAt: null, ...over,
});
function Opener() {
  const call = useCall();
  return <button type="button" onClick={() => call.open({ leadId: 'l1', leadName: 'Blue Cafe', to: '+91 98765 43210', numbers: ['+91 98765 43210'] })}>Open call</button>;
}
const page = (over: Record<string, unknown> = {}) => {
  const api = mockApi(routes({
    [`GET ${CRM}/calls/active`]: { call: null }, [`GET ${CRM}/calls/connections`]: { connections: [] },
    [`GET ${CRM}/calls/setup`]: { configured: true, providers: [], agentNumber: null, note: '' },
    [`POST ${CRM}/calls`]: { log: log(), dial: '919876543210', call: record({}, { id: 'c1' }) }, [`GET ${CRM}/calls/k1`]: log(), ...over,
  }));
  renderPage(<CallProvider><Opener /></CallProvider>, { session: member, definition });
  return api;
};
const button = (name: string) => screen.getByRole('button', { name });

describe('talking from the browser', () => {
  it('dials, mutes, holds, presses keys and hangs up', async () => {
    const api = page();
    await userEvent.click(button('Open call'));
    await screen.findByLabelText('Your phone');
    await pick('Talk from', 'This browser');
    expect(screen.queryByLabelText('Your phone')).not.toBeInTheDocument();
    await userEvent.click(button('Start Call'));
    expect(await screen.findByRole('button', { name: 'Mute' })).toBeDisabled();
    const agent = FakeAgent.last;
    expect(agent.call.mock.calls[0]).toEqual(['sip:919876543210@registrar.vobiz.ai', expect.objectContaining({ extraHeaders: ['X-VOBIZ-JWT: jwt'] })]);
    expect(api.to(`POST ${CRM}/calls`)[0]!.body).toMatchObject({ talkFrom: 'BROWSER', to: '+91 98765 43210' });
    agent.session.emit('progress');
    agent.session.emit('accepted');
    await userEvent.click(button('Mute'));
    expect(agent.session.mute).toHaveBeenCalled();
    expect(button('Mute')).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(button('Mute'));
    expect(agent.session.unmute).toHaveBeenCalled();
    await userEvent.click(button('Hold'));
    expect(button('Hold')).toHaveAttribute('aria-pressed', 'true');
    expect(document.querySelector<HTMLAudioElement>('audio[data-webphone]')!.muted).toBe(true);
    await userEvent.click(button('Hold'));
    expect(agent.session.unhold).toHaveBeenCalled();
    await userEvent.click(button('Keypad'));
    await userEvent.click(button('5'));
    expect(agent.session.sendDTMF).toHaveBeenCalledWith('5');
    api.set(`GET ${CRM}/calls/k1`, log({ live: false, status: 'COMPLETED', talkSeconds: 7 }));
    await userEvent.click(button('End call'));
    expect(await screen.findByRole('button', { name: 'Call again' })).toBeInTheDocument();
    expect(reported(api)).toEqual(['RINGING', 'IN_PROGRESS', 'COMPLETED']);
  });

  it('logs nothing when this browser cannot sign in', async () => {
    const api = page({ [TOKEN]: token({ available: false, reason: 'Calling is not switched on for you.' }) });
    await userEvent.click(button('Open call'));
    await screen.findByLabelText('Your phone');
    await pick('Talk from', 'This browser');
    await userEvent.click(button('Start Call'));
    expect(await screen.findByText('Calling is not switched on for you.')).toBeInTheDocument();
    expect(api.to(`POST ${CRM}/calls`)).toHaveLength(0);
  });

  it('closes a call that a reload cut off', async () => {
    const api = page({ [`GET ${CRM}/calls/active`]: { call: log() }, [EVENT]: log({ live: false, status: 'COMPLETED' }) });
    expect(await screen.findByText(/This call is not in this tab/)).toBeInTheDocument();
    await userEvent.click(button('End call'));
    expect(await screen.findByRole('button', { name: 'Call again' })).toBeInTheDocument();
    expect(reported(api)).toEqual(['COMPLETED']);
  });
});
