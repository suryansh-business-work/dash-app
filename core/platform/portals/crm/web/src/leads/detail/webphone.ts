/**
 * The phone in the browser: one for the tab, so a call goes on while people move between pages. It signs in at the
 * calling provider with a short-lived token (Integrations issues it), dials, and tells the server how the call goes
 * (`POST /calls/:log/browser`); the lead's log and the call window follow the server. The SIP library loads only when
 * somebody talks from the browser.
 */
import { errorMessage } from '@dashapp/platform-ui';
import { useSyncExternalStore } from 'react';
import type { RTCSession, UA } from 'vobiz-jssip';
import { browserEvent, browserPresence, browserToken, type BrowserState, type BrowserToken } from './callingApi.ts';

const DOMAIN = 'registrar.vobiz.ai';
const SERVER = `wss://${DOMAIN}:5063`;
/** Finds the address this browser is reached at, behind a router. */
const ICE = [{ urls: ['stun:stun.l.google.com:19302'] }];
const SIGN_IN_MS = 15_000;
/** Integrations takes a browser for gone after two reports it misses. */
const PRESENCE_MS = 5 * 60_000;
/** A token that ends sooner is not worth starting a call with. */
const SPARE_MS = 10 * 60_000;

export type PhoneCallState = { log: string; talking: boolean; muted: boolean; held: boolean; holding: boolean };
export type PhoneState = { signedIn: boolean; call: PhoneCallState | null };

let state: PhoneState = { signedIn: false, call: null };
const listeners = new Set<() => void>();
let ua: UA | null = null;
let token: BrowserToken | null = null;
let session: RTCSession | null = null;
let presence: ReturnType<typeof setInterval> | undefined;
const audio = () => {
  const found = document.querySelector<HTMLAudioElement>('audio[data-webphone]');
  if (found) return found;
  const el = document.createElement('audio');
  el.dataset.webphone = '';
  el.autoplay = true;
  document.body.append(el);
  return el;
};

function set(next: Partial<PhoneState>) {
  state = { ...state, ...next };
  listeners.forEach((l) => l());
}
const setCall = (next: Partial<PhoneCallState>) => { if (state.call) set({ call: { ...state.call, ...next } }); };

export const phoneState = () => state;
export function usePhone(): PhoneState {
  return useSyncExternalStore((l) => { listeners.add(l); return () => listeners.delete(l); }, phoneState);
}

/** Leaves the provider; a call that goes on ends. */
export function signOut() {
  clearInterval(presence);
  const old = ua;
  ua = null;
  token = null;
  session = null;
  old?.stop();
  set({ signedIn: false, call: null });
}

/** Signs this browser in for calls; the reason as an error when it cannot. A phone that is signed in stays so. */
export async function signIn(org: string): Promise<void> {
  if (ua && state.signedIn && token && Date.parse(token.expiresAt!) - Date.now() > SPARE_MS) return;
  if (state.call) throw new Error('Finish your current call before starting another.');
  signOut();
  const got = await browserToken(org);
  if (!got.available) throw new Error(got.reason ?? 'Calling from the browser is not available.');
  const { UA: Agent, WebSocketInterface } = await import('vobiz-jssip');
  const agent = new Agent({
    sockets: [new WebSocketInterface(SERVER)], uri: `${got.identity}@${DOMAIN}`, password: ' ', register_expires: 120, session_timers: false,
  });
  agent.registrator().setExtraHeaders([`X-Vobiz-Jwt: ${got.token}`]);
  ua = agent;
  token = got;
  const report = (registered: boolean, error = '') => { browserPresence(org, registered, error).catch(() => undefined); };
  await new Promise<void>((done, fail) => {
    const refuse = (why: string) => { clearTimeout(late); signOut(); report(false, why); fail(new Error(why)); };
    const gone = (why: string) => { if (ua === agent) { set({ signedIn: false }); report(false, why); } };
    let was = false;
    const late = setTimeout(() => refuse('The calling provider did not answer. Check your connection and try again.'), SIGN_IN_MS);
    agent.on('registered', () => {
      clearTimeout(late);
      was = true;
      if (!state.signedIn) report(true);
      set({ signedIn: true });
      done();
    });
    // The provider takes a browser off its list when the line drops; the library signs in again by itself.
    agent.on('unregistered', () => gone(''));
    agent.on('registrationFailed', (e) => {
      const why = `The calling provider refused the sign-in: ${e.cause}.`;
      // Later on a refusal must not cut off a call.
      if (was) gone(why);
      else refuse(why);
    });
    agent.start();
  });
  presence = setInterval(() => report(state.signedIn), PRESENCE_MS);
}

/** How a call that did not come about ended, in the server's words. */
export function outcomeOf(cause: string, ours: boolean): BrowserState {
  if (cause === 'Busy') return 'BUSY';
  if (ours && cause === 'Canceled') return 'NO_ANSWER';
  return ['No Answer', 'Rejected', 'Canceled', 'Unavailable', 'Request Timeout'].includes(cause) ? 'NO_ANSWER' : 'FAILED';
}

const MICROPHONE = 'The browser may not use the microphone. Allow it for this site and call again.';

/** What the server was told, in order: a late "ringing" must not overtake the end. `settled` waits until it took it in. */
let told: Promise<unknown> = Promise.resolve();
export const settled = () => told;

/** Dials for the call `log`; from here on the server hears how it goes. */
export function dial(org: string, log: string, number: string) {
  const tell = (status: BrowserState, error = '') => { told = told.then(() => browserEvent(org, log, status, error)).catch(() => undefined); };
  const over = (status: BrowserState, error = '') => {
    audio().muted = false;
    session = null;
    set({ call: null });
    tell(status, error);
  };
  let made: RTCSession;
  try {
    set({ call: { log, talking: false, muted: false, held: false, holding: false } });
    made = ua!.call(`sip:${number}@${DOMAIN}`, {
      mediaConstraints: { audio: true, video: false }, pcConfig: { iceServers: ICE }, extraHeaders: [`X-VOBIZ-JWT: ${token!.token}`],
    });
  } catch (e) {
    over('FAILED', errorMessage(e));
    return;
  }
  session = made;
  made.connection?.addEventListener('track', (e) => { audio().srcObject = e.streams[0] ?? new MediaStream([e.track]); });
  made.on('progress', () => tell('RINGING'));
  made.on('accepted', () => { setCall({ talking: true }); tell('IN_PROGRESS'); });
  made.on('ended', () => over('COMPLETED'));
  made.on('failed', (e) => {
    const status = outcomeOf(e.cause, e.originator === 'local');
    over(status, status === 'FAILED' ? (e.cause === 'User Denied Media Access' ? MICROPHONE : e.cause) : '');
  });
}

export function toggleMute() {
  if (!session || !state.call) return;
  const muted = !state.call.muted;
  if (muted) session.mute({ audio: true });
  else session.unmute({ audio: true });
  setCall({ muted });
}

/** Holds or takes up the call: the other side hears nothing, and we do not hear them. */
export function toggleHold() {
  if (!session || !state.call || state.call.holding) return;
  const held = !state.call.held;
  const done = () => { audio().muted = held; setCall({ held, holding: false }); };
  setCall({ holding: true });
  const asked = held ? session.hold({}, done) : session.unhold({}, done);
  // The library refuses while another change is on its way.
  if ((asked as unknown) === false) setCall({ holding: false });
}

/** A key of the keypad, for "press 1 for …". */
export const pressKey = (key: string) => session?.sendDTMF(key);

/** Hangs up the call of `log`; false when it is not in this tab. */
export function hangUp(log: string): boolean {
  if (!session || state.call?.log !== log) return false;
  session.terminate();
  return true;
}
