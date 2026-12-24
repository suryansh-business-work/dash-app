import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { expect } from 'vitest';
import type { Day, DayDetail, Days, Project } from '../../shared/api.ts';
import type { Answers, Bridge, Command, Failure, Reply } from '../../shared/commands.ts';
import type { Look, PairingState, Snapshot } from '../../shared/state.ts';
import { heartbeatOf, merged, settingsOf, START } from '../../main/test/answers.ts';
import { App } from '../App.tsx';

const { person, org, today, presence, mayRecord } = heartbeatOf();

export const PROJECTS: Project[] = [
  { id: 'p1', name: 'Website', code: 'WEB', client: 'Acme', color: '#4a1fb8', tasks: [{ id: 't1', title: 'Homepage', mine: true }, { id: 't2', title: 'Prices', mine: false }] },
  { id: 'p2', name: 'Support', code: 'SUP', client: '', color: '#d10f49', tasks: [] },
];

const base: Snapshot = {
  version: '1.0.0', platform: 'win32', now: START, keyStore: true, diskFull: false, phase: 'ready', look: null, pairing: null, signedOut: null,
  prefs: { theme: 'system', sound: true, openAtLogin: false, login: '', progress: 'bar', background: true, autoUpdate: true, opacity: 100 },
  account: { person, org }, online: true, serverOffsetMs: 0, mayRecord, consent: null, settings: settingsOf(), today, presence, projects: PROJECTS, defaultProject: null,
  recording: { state: 'stopped', pause: null, idle: false, startedAt: null, activeMs: 0, project: null, task: null, note: '', keys: 0, clicks: 0, lastShotAt: null },
  work: { project: null, task: null, note: '' }, waiting: { intervals: 0, screenshots: 0 }, lastSentAt: null, notices: [], unread: 0, permissions: [],
  update: { status: 'none', version: null, notes: '', required: false, progress: 0, inApp: false, checkedAt: null }, told: null, closing: false,
};
type Change = { [K in keyof Snapshot]?: Snapshot[K] | Partial<NonNullable<Snapshot[K]>> };
const changed = (state: Snapshot, change: Change): Snapshot => merged(state, change as Partial<Snapshot>);
export const snapshotOf = (change: Change = {}): Snapshot => changed(base, change);

export const LOOK: Look = {
  link: '', name: '', heading: '', text: '', image: null, imageDark: null, imageAlt: '', imageRight: false, panelTitle: '', panelText: '', brandColor: null, logo: null, support: '',
};
export const PAIRING: PairingState = { status: 'waiting', userCode: 'K7QM-R4TD', portalUrl: 'https://tracker.dashapp.cloud', expiresAt: START, browserOpened: true, message: '' };

export const dayOf = (change: Partial<Day> = {}): Day => ({
  day: '2026-09-21', status: 'done', targetMs: 28_800_000, activeMs: 0, offComputerMs: 0, workedMs: 0, idleMs: 0, activity: null, name: null, ...change,
});
const NO_TIME: Days['total'] = { targetMs: 0, activeMs: 0, offComputerMs: 0, workedMs: 0, idleMs: 0, missingMs: 0, overMs: 0, activity: null };
export const daysOf = (days: Day[], total: Partial<Days['total']> = {}): Days => ({ days, total: { ...NO_TIME, ...total } });
export const EMPTY_DAY: DayDetail = { day: dayOf(), sessions: [], apps: [], screenshots: [], attendance: null };

export const failure = (message: string, fields: Record<string, string> = {}, code = 'invalid-input'): Reply => ({ ok: false, error: { code, message, fields } satisfies Failure });

const defaults: { [C in keyof Answers]?: Answers[C] } = { 'time.days': daysOf([dayOf()]), 'time.day': EMPTY_DAY, 'claims.list': [], 'messages.list': { messages: [], unread: 0 }, 'time.save': true, 'places.list': [], 'notices.list': [], 'shot.last': null,
  earnings: { currency: 'EUR', rate: null, today: { workedMs: 0, amount: 0 }, month: { workedMs: 0, amount: 0 } },
};

/** A bridge that answers from memory and keeps what was asked of it. */
export function fakeBridge(first: Snapshot) {
  const answers = new Map<Command, (payload: unknown) => Reply | Promise<Reply>>();
  const calls: [Command, unknown][] = [];
  const listeners = new Set<(state: Snapshot) => void>();
  const bridge: Bridge = {
    async call(command, payload) {
      calls.push([command, payload]);
      const own = answers.get(command);
      if (own) return own(payload);
      return { ok: true, value: command === 'state' ? first : defaults[command as keyof Answers] };
    },
    onState(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
  return {
    bridge, calls, listeners,
    /** What was sent with one command, in order. */
    sent: (command: Command) => calls.filter(([name]) => name === command).map(([, payload]) => payload),
    answer(command: Command, value: unknown) {
      answers.set(command, () => ({ ok: true, value }));
    },
    reply(command: Command, reply: Reply | (() => Reply | Promise<Reply>)) {
      answers.set(command, typeof reply === 'function' ? reply : () => reply);
    },
  };
}

/** Starts the window with a state, and a way to send it another one. */
export async function open(change: Change = {}, prepare: (fake: ReturnType<typeof fakeBridge>) => void = () => {}) {
  let state = snapshotOf(change);
  const fake = fakeBridge(state);
  prepare(fake);
  const user = userEvent.setup();
  const view = render(<App bridge={fake.bridge} nonce="n0nce" />);
  await act(async () => {});
  return {
    ...fake, ...view, user,
    async update(next: Change) {
      state = changed(state, next);
      await act(async () => fake.listeners.forEach((listener) => listener(state)));
    },
    go: (page: string) => user.click(screen.getByRole('button', { name: new RegExp(`^${page}`) })),
    press: (name: string | RegExp) => user.click(screen.getByRole('button', { name })),
  };
}

/** Nothing a screen reader or a keyboard would stumble over. The colours are checked in the real window: jsdom has none. */
export async function expectAccessible(): Promise<void> {
  const { violations } = await act(() => axe.run(document, { rules: { 'color-contrast': { enabled: false } } }));
  expect(violations.map(({ id, nodes }) => `${id}: ${nodes.map(({ html }) => html).join(' ')}`)).toEqual([]);
}
