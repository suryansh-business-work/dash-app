import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { afterEach } from 'vitest';
import type { Capture } from '../../src/audio/capture.js';
import { BYTES_PER_SECOND, WAV_HEADER_BYTES, segmentPath } from '../../src/audio/files.js';
import type { CallbackEvent, Channel } from '../../src/callback/notifier.js';
import type { MeetBrowser, MeetPage, PageSnapshot } from '../../src/meet/driver.js';
import { SessionManager, type ManagerOptions } from '../../src/sessions/manager.js';
import type { SessionDeps } from '../../src/sessions/session.js';
import type { SessionSpec } from '../../src/sessions/spec.js';
import { TIMING, type Timing } from '../../src/sessions/timing.js';
import type { SpeechEngine, SpokenLine, TranscribeRequest } from '../../src/stt/engine.js';

/** What the portal's own tests sign with, and a longer one. */
export const SECRET = 'a-test-secret-of-at-least-24-chars';

/** A WAV of this many seconds: loud (some tone) or silent (zeros). */
export function wav(seconds: number, loud = true): Buffer {
  const body = Buffer.alloc(Math.round(seconds * BYTES_PER_SECOND));
  if (loud) for (let at = 0; at + 1 < body.length; at += 2) body.writeInt16LE(at % 4 === 0 ? 3000 : -3000, at);
  return Buffer.concat([Buffer.alloc(WAV_HEADER_BYTES), body]);
}

export const SPEC: SessionSpec = {
  id: 'm1-1',
  org: 'acme',
  meetingUrl: 'https://meet.google.com/abc-defg-hij',
  displayName: 'Note Taker',
  language: 'mixed',
  maxMinutes: 120,
  segmentSeconds: 300,
  aloneMinutes: 5,
  consentMessage: 'This meeting is recorded for notes.',
  audioRetentionHours: 0,
  callback: 'https://ai.example.com/api/notetaker/worker/acme/events',
};

export const spec = (over: Partial<SessionSpec> = {}): SessionSpec => ({ ...SPEC, ...over });

export type Look = 'loading' | 'prejoin' | 'waiting' | 'in' | 'ended' | 'removed' | 'denied' | 'verify' | 'invalid' | 'signin';

const TEXT: Record<Look, string> = {
  loading: '',
  prejoin: 'Ready to join?',
  waiting: 'Asking to be let in…',
  in: 'Meeting details',
  ended: 'The call has ended',
  removed: 'You’ve been removed from the meeting',
  denied: 'Someone in the call denied your request to join',
  verify: 'Our systems have detected unusual traffic',
  invalid: 'Check your meeting code',
  signin: 'You can’t join this video call',
};

export function snap(look: Look, people = 3): PageSnapshot {
  return {
    text: TEXT[look],
    leaveButton: look === 'in',
    nameInput: look === 'prejoin',
    joinButton: look === 'prejoin',
    peopleLabel: look === 'in' ? `People ${people}` : null,
  };
}

export class FakePage implements MeetPage {
  gone = false;
  look: () => PageSnapshot = () => snap('prejoin');
  readonly calls: string[] = [];
  chat = true;
  asks = true;

  async snapshot(): Promise<PageSnapshot> {
    return this.look();
  }

  async prepare(): Promise<void> {
    this.calls.push('prepare');
  }

  async askToJoin(name: string): Promise<boolean> {
    this.calls.push(`ask:${name}`);
    return this.asks;
  }

  async sendChat(message: string): Promise<boolean> {
    this.calls.push(`chat:${message}`);
    return this.chat;
  }

  async leave(): Promise<void> {
    this.calls.push('leave');
  }
}

class FakeCapture implements Capture {
  running = true;

  async stop(): Promise<void> {
    this.running = false;
  }
}

export class FakeEngine implements SpeechEngine {
  readonly name = 'fake';
  readonly calls: TranscribeRequest[] = [];
  fail: Error | null = null;
  lines: SpokenLine[] = [{ startMs: 500, endMs: 1500, speaker: '', text: 'Hello everyone' }];

  async transcribe(request: TranscribeRequest): Promise<SpokenLine[]> {
    this.calls.push(request);
    if (this.fail) throw this.fail;
    return this.lines;
  }
}

export class FakeChannel implements Channel {
  readonly sent: CallbackEvent[] = [];
  undelivered = 0;
  retried = 0;

  async send(event: CallbackEvent): Promise<void> {
    this.sent.push(event);
  }

  async settled(): Promise<void> {}

  async retryLater(): Promise<void> {
    this.retried += 1;
  }
}

const tick = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

export const FAST: Timing = {
  ...TIMING,
  joinPollMs: 1_000,
  meetingPollMs: 5_000,
  joinScreenMs: 60_000,
  askRetryMs: 15_000,
};

const made: string[] = [];

afterEach(async () => {
  for (const dir of made.splice(0)) await rm(dir, { recursive: true, force: true });
});

export async function tempDir(): Promise<string> {
  const dir = await mkdtemp(path.join(os.tmpdir(), 'capture-test-'));
  made.push(dir);
  return dir;
}

/** Writes part `index` of a session, as ffmpeg would. */
export async function part(dir: string, index: number, seconds: number, loud = true): Promise<void> {
  await writeFile(segmentPath(dir, index), wav(seconds, loud));
}

export interface World {
  dir: string;
  clock: { t: number };
  page: FakePage;
  engine: FakeEngine;
  channel: FakeChannel;
  deps: SessionDeps;
  captures: FakeCapture[];
  sinks: { created: string[]; removed: string[] };
  /** Runs at every pause of the session: moves the page, writes parts. */
  onSleep: (count: number) => void | Promise<void>;
  sleeps: number;
  free: number;
  launches: number;
  browserClosed: number;
  /** Replaces the launch (a browser that never starts, one that fails). */
  launch: (() => Promise<MeetBrowser>) | null;
  callbacks: string[];
  /** While true, the session's pauses do not end until it is told to leave. */
  hold: boolean;
}

/** A session's surroundings, all fake: a page that shows what a test says, a clock the session moves by sleeping. */
export async function world(over: Partial<SessionDeps> = {}): Promise<World> {
  const dir = await tempDir();
  const w: World = {
    dir,
    clock: { t: 1_700_000_000_000 },
    page: new FakePage(),
    engine: new FakeEngine(),
    channel: new FakeChannel(),
    captures: [],
    sinks: { created: [], removed: [] },
    onSleep: () => undefined,
    sleeps: 0,
    free: 100 * 1024 ** 3,
    launches: 0,
    browserClosed: 0,
    launch: null,
    callbacks: [],
    hold: false,
    deps: undefined as unknown as SessionDeps,
  };
  const browser: MeetBrowser = {
    open: async () => w.page,
    close: async () => {
      w.browserClosed += 1;
    },
  };
  w.deps = {
    launch: async () => {
      w.launches += 1;
      return w.launch ? w.launch() : browser;
    },
    sinks: {
      create: async (id) => {
        w.sinks.created.push(id);
        return { name: 'sink_1', module: '7' };
      },
      remove: async (sink) => {
        w.sinks.removed.push(sink.module);
      },
    },
    capture: () => {
      const capture = new FakeCapture();
      w.captures.push(capture);
      return capture;
    },
    engine: w.engine,
    notifier: {
      channel: (url) => {
        w.callbacks.push(url);
        return w.channel;
      },
    },
    now: () => w.clock.t,
    sleep: async (ms, signal) => {
      if (signal.aborted) return;
      if (w.hold) {
        await new Promise<void>((resolve) => signal.addEventListener('abort', () => resolve(), { once: true }));
        return;
      }
      w.clock.t += ms;
      w.sleeps += 1;
      await w.onSleep(w.sleeps);
      await tick();
    },
    timing: FAST,
    freeBytes: async () => w.free,
    hardFreeBytes: 1024,
    admissionTimeoutSeconds: 600,
    ...over,
  };
  return w;
}

/** The events of a kind, in the order they were told. */
export const statuses = (w: World): string[] => w.channel.sent.filter((e) => e.event === 'status').map((e) => String(e.state));
export const segments = (w: World): CallbackEvent[] => w.channel.sent.filter((e) => e.event === 'segment');

/** A manager over a world: sessions are written under the world's folder. */
export function managerOf(w: World, over: Partial<ManagerOptions> = {}): SessionManager {
  return new SessionManager({ maxSessions: 1, workDir: w.dir, minFreeMb: 1, ttlMs: 6 * 3_600_000, deps: w.deps, ...over });
}

/** Waits until `check` is true (work that goes on in the background), or fails. */
export async function waitFor(check: () => boolean, ms = 3000): Promise<void> {
  const until = Date.now() + ms;
  while (!check()) {
    if (Date.now() > until) throw new Error('Nothing happened in time');
    await tick();
  }
}
