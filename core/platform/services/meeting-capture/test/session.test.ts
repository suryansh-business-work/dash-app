import { readdir } from 'node:fs/promises';
import { describe, expect, it } from 'vitest';
import { MeetingSession } from '../src/sessions/session.js';
import type { SessionSpec } from '../src/sessions/spec.js';
import { FAST, FakePage, part, segments, snap, spec, statuses, world, type Look, type World } from './helpers/world.js';
import { operations } from './helpers/quiet.js';

/** Starts a session in a fake world and waits until it is over and everything is told. */
async function run(w: World, over: Partial<SessionSpec> = {}): Promise<MeetingSession> {
  const session = new MeetingSession(spec(over), w.dir, w.deps);
  session.start();
  await session.done;
  await session.flush();
  return session;
}

/** The last status the portal was told. */
const last = (w: World): Record<string, unknown> => w.channel.sent.filter((e) => e.event === 'status').at(-1) ?? {};

/** A page that shows these looks, one per pause of the session, the last one for ever. */
function sequence(w: World, looks: Look[], people = 3): void {
  w.page.look = () => snap(looks[Math.min(w.sleeps, looks.length - 1)] ?? 'loading', people);
}

describe('a meeting from the join to the end', () => {
  it('asks to join as a guest, waits to be let in, records, and tells the portal every step and every part', async () => {
    const w = await world();
    let people = 3;
    w.page.look = () => snap(w.sleeps === 0 ? 'prejoin' : w.sleeps === 1 ? 'waiting' : 'in', people);
    w.onSleep = async (n) => {
      if (n === 3) {
        await part(w.dir, 0, 2);
        await part(w.dir, 1, 1.5);
      }
      if (n === 5) people = 0;
    };
    const session = await run(w);

    expect(w.page.calls).toEqual(['prepare', 'ask:Note Taker', 'chat:This meeting is recorded for notes.', 'leave']);
    expect(statuses(w)).toEqual(['JOINING', 'WAITING_ADMISSION', 'IN_MEETING', 'LEFT']);
    expect(last(w)).toMatchObject({ state: 'LEFT', reasonCode: 'ALONE', reason: 'Everyone else left the call', segmentsTotal: 2, recordedSeconds: 3.5, participants: 0 });
    expect(typeof last(w).admittedAt).toBe('string');
    expect(typeof last(w).endedAt).toBe('string');

    const parts = segments(w);
    expect(parts.map((p) => [p.index, p.startMs, p.seconds, p.audioKept])).toEqual([
      [0, 0, 2, false],
      [1, 2000, 1.5, false],
    ]);
    expect(parts[1]?.lines).toEqual([{ startMs: 2500, endMs: 3500, speaker: '', text: 'Hello everyone' }]);
    expect(w.engine.calls.map((c) => [c.language, c.seconds])).toEqual([['mixed', 2], ['mixed', 1.5]]);
    expect(await readdir(w.dir)).toEqual([]);
    expect(w.sinks).toEqual({ created: ['m1-1'], removed: ['7'] });
    expect(w.browserClosed).toBe(1);
    expect(w.callbacks).toEqual(['https://ai.example.com/api/notetaker/worker/acme/events']);
    expect(session.state).toBe('LEFT');
    expect(session.finished).toBe(true);
    expect(await session.view()).toMatchObject({ state: 'LEFT', reasonCode: 'ALONE', segmentsTotal: 2, recordedSeconds: 3.5, participants: 0 });
  });

  it('has no consent message to post when there is none, and goes on when it cannot be posted', async () => {
    const quiet = await world();
    sequence(quiet, ['in', 'ended']);
    await run(quiet, { consentMessage: '' });
    expect(quiet.page.calls.some((c) => c.startsWith('chat:'))).toBe(false);

    const noChat = await world();
    noChat.page.chat = false;
    sequence(noChat, ['in', 'ended']);
    await run(noChat);
    expect(last(noChat)).toMatchObject({ state: 'LEFT', reasonCode: 'MEETING_ENDED' });
    expect(operations()).toContain('consent.not_posted');

    const broken = await world();
    broken.page.sendChat = async () => {
      throw new Error('detached');
    };
    sequence(broken, ['in', 'ended']);
    await run(broken);
    expect(operations()).toContain('consent.failed');
  });

  it('ends when the meeting ends, when it is removed, and at the time limit', async () => {
    const ended = await world();
    sequence(ended, ['in', 'in', 'ended']);
    await run(ended);
    expect(last(ended)).toMatchObject({ state: 'LEFT', reasonCode: 'MEETING_ENDED', reason: 'The meeting ended' });

    const removed = await world();
    sequence(removed, ['in', 'removed']);
    await run(removed);
    expect(last(removed)).toMatchObject({ state: 'LEFT', reasonCode: 'REMOVED' });

    const long = await world();
    sequence(long, ['in']);
    await run(long, { maxMinutes: 5 });
    expect(last(long)).toMatchObject({ state: 'LEFT', reasonCode: 'MAX_MINUTES' });
    expect(long.clock.t - Number(new Date(String(last(long).admittedAt)))).toBeGreaterThanOrEqual(5 * 60_000);
  });

  it('stays while others are there, and leaves when it has been alone long enough', async () => {
    const w = await world();
    sequence(w, ['in'], 0);
    await run(w, { aloneMinutes: 2 });
    expect(last(w)).toMatchObject({ reasonCode: 'ALONE' });
    const alone = Number(new Date(String(last(w).endedAt))) - Number(new Date(String(last(w).admittedAt)));
    expect(alone).toBeGreaterThanOrEqual(2 * 60_000);

    const crowd = await world();
    // A page whose people button is not shown does not count as alone.
    crowd.page.look = () => ({ ...snap('in'), peopleLabel: crowd.sleeps > 40 ? null : 'People 0' });
    crowd.onSleep = () => undefined;
    await run(crowd, { maxMinutes: 5, aloneMinutes: 30 });
    expect(last(crowd)).toMatchObject({ reasonCode: 'MAX_MINUTES' });
  });
});

describe('a meeting that cannot be joined', () => {
  const cases: [Look, string][] = [
    ['denied', 'DENIED'],
    ['verify', 'VERIFICATION_REQUIRED'],
    ['invalid', 'INVALID_LINK'],
    ['signin', 'SIGN_IN_REQUIRED'],
    ['ended', 'MEETING_ENDED'],
    ['removed', 'REMOVED'],
  ];
  it.each(cases)('fails with a code when the page says %s', async (look, code) => {
    const w = await world();
    sequence(w, ['prejoin', 'waiting', look]);
    await run(w);
    expect(statuses(w)).toEqual(['JOINING', 'WAITING_ADMISSION', 'FAILED']);
    expect(last(w)).toMatchObject({ state: 'FAILED', reasonCode: code, segmentsTotal: 0, admittedAt: null });
    expect(w.sinks.removed).toEqual(['7']);
    expect(w.browserClosed).toBe(1);
    expect(w.captures).toHaveLength(0);
    expect(w.page.calls).not.toContain('leave');
  });

  it('gives up when nobody lets it in', async () => {
    const w = await world({ admissionTimeoutSeconds: 60 });
    sequence(w, ['waiting']);
    await run(w);
    expect(last(w)).toMatchObject({ state: 'FAILED', reasonCode: 'ADMISSION_TIMEOUT', reason: 'Nobody let the note taker into the call in time' });
    expect(w.clock.t).toBeGreaterThanOrEqual(1_700_000_000_000 + 60_000);
  });

  it('gives up when the join screen never shows, and when the page does not take the request', async () => {
    const blank = await world();
    sequence(blank, ['loading']);
    await run(blank);
    expect(last(blank)).toMatchObject({ reasonCode: 'INTERNAL', reason: 'Google Meet did not show its join screen in time' });

    const stuck = await world();
    stuck.page.asks = false;
    sequence(stuck, ['prejoin']);
    await run(stuck);
    expect(last(stuck)).toMatchObject({ reasonCode: 'INTERNAL', reason: 'Google Meet did not take the request to join' });
    expect(stuck.page.calls.filter((c) => c.startsWith('ask:'))).toHaveLength(FAST.maxAsks);
  });

  it('keeps going when pressing the button fails once', async () => {
    const w = await world();
    let first = true;
    w.page.askToJoin = async () => {
      if (first) {
        first = false;
        throw new Error('detached');
      }
      return true;
    };
    w.page.look = () => snap(w.sleeps < 20 ? 'prejoin' : w.sleeps < 22 ? 'in' : 'ended');
    await run(w);
    expect(operations()).toContain('session.ask_failed');
    expect(last(w)).toMatchObject({ state: 'LEFT' });
  });

  it('fails when the browser dies while joining, or does not start in time', async () => {
    const dead = await world();
    dead.page.gone = true;
    await run(dead);
    expect(last(dead)).toMatchObject({ state: 'FAILED', reasonCode: 'BROWSER_CRASHED' });

    const slow = await world({ timing: { ...FAST, launchMs: 20 } });
    let closed = 0;
    slow.launch = () =>
      new Promise((resolve) => {
        setTimeout(() => resolve({ open: async () => slow.page, close: async () => void (closed += 1) }), 60);
      });
    await run(slow);
    expect(last(slow)).toMatchObject({ reasonCode: 'INTERNAL', reason: 'The browser did not start in time' });
    await new Promise((resolve) => setTimeout(resolve, 90));
    expect(closed).toBe(1);

    const unknown = await world();
    unknown.page.snapshot = async () => {
      throw new Error('boom with a secret in it');
    };
    await run(unknown);
    expect(last(unknown)).toMatchObject({ reasonCode: 'INTERNAL', reason: 'The note taker failed unexpectedly' });
    expect(JSON.stringify(unknown.channel.sent)).not.toContain('secret in it');
  });
});

describe('being asked to leave', () => {
  it('leaves a call it is in, and answers the final state', async () => {
    const w = await world();
    sequence(w, ['in']);
    const session = new MeetingSession(spec(), w.dir, w.deps);
    w.onSleep = async (n) => {
      if (n === 2) await part(w.dir, 0, 2);
      if (n === 3) void session.leave();
    };
    session.start();
    await session.done;
    await session.flush();
    expect(last(w)).toMatchObject({ state: 'LEFT', reasonCode: 'LEAVE_REQUESTED', segmentsTotal: 1 });
    expect(w.page.calls).toContain('leave');
    expect(segments(w)).toHaveLength(1);
  });

  it('leaves before it was let in, without pressing anything in the call', async () => {
    const w = await world();
    sequence(w, ['waiting']);
    const session = new MeetingSession(spec(), w.dir, w.deps);
    w.onSleep = (n) => {
      if (n === 2) void session.leave();
    };
    session.start();
    await session.done;
    await session.flush();
    expect(last(w)).toMatchObject({ state: 'LEFT', reasonCode: 'LEAVE_REQUESTED', segmentsTotal: 0, admittedAt: null });
    expect(w.page.calls).not.toContain('leave');
    expect(w.captures).toHaveLength(0);
  });

  it('leaves while the browser is still starting, and closes it when it arrives', async () => {
    const w = await world();
    let closed = 0;
    let arrive: (() => void) | undefined;
    w.launch = () =>
      new Promise((resolve) => {
        arrive = () => resolve({ open: async () => w.page, close: async () => void (closed += 1) });
      });
    const session = new MeetingSession(spec(), w.dir, w.deps);
    session.start();
    await new Promise((resolve) => setImmediate(resolve));
    await session.leave();
    await session.flush();
    expect(session.state).toBe('LEFT');
    expect(last(w)).toMatchObject({ state: 'LEFT', reasonCode: 'LEAVE_REQUESTED' });
    arrive?.();
    await new Promise((resolve) => setImmediate(resolve));
    expect(closed).toBe(1);
  });

  it('starts once however often it is told to, and can be asked to leave twice', async () => {
    const w = await world();
    sequence(w, ['in']);
    const session = new MeetingSession(spec(), w.dir, w.deps);
    await session.done;
    session.start();
    session.start();
    await Promise.all([session.leave(), session.leave()]);
    expect(w.launches).toBe(1);
    expect(session.state).toBe('LEFT');
  });
});

describe('what goes wrong in a call', () => {
  it('fails, keeping what was recorded, when the recording stops', async () => {
    const w = await world();
    sequence(w, ['in']);
    w.onSleep = async (n) => {
      if (n === 2) {
        await part(w.dir, 0, 2);
        await part(w.dir, 1, 1.2);
      }
      if (n === 3) w.captures[0]!.running = false;
    };
    await run(w);
    expect(last(w)).toMatchObject({ state: 'FAILED', reasonCode: 'CAPTURE_FAILED', segmentsTotal: 2 });
    expect(segments(w)).toHaveLength(2);
  });

  it('stops before the disk is full, keeping what it has', async () => {
    const w = await world();
    sequence(w, ['in']);
    w.onSleep = async (n) => {
      if (n === 2) {
        await part(w.dir, 0, 2);
        await part(w.dir, 1, 1.2);
      }
      if (n === 3) w.free = 10;
    };
    await run(w);
    expect(last(w)).toMatchObject({ state: 'FAILED', reasonCode: 'DISK_FULL', reason: 'The worker ran out of room to record', segmentsTotal: 2 });
    expect(segments(w)).toHaveLength(2);
  });

  it('opens a new browser into the same call when the tab is lost, and says nothing new', async () => {
    const w = await world();
    sequence(w, ['in']);
    w.onSleep = (n) => {
      if (n === 2) {
        w.page.gone = true;
        const fresh = new FakePage();
        fresh.look = () => snap(w.sleeps > 4 ? 'ended' : 'in');
        w.page = fresh;
      }
    };
    await run(w);
    expect(w.launches).toBe(2);
    expect(statuses(w)).toEqual(['JOINING', 'IN_MEETING', 'LEFT']);
    expect(last(w)).toMatchObject({ state: 'LEFT', reasonCode: 'MEETING_ENDED' });
    expect(operations()).toContain('session.rejoin');
  });

  it('rejoins when the page stays something other than the call for too long, and gives up after two tries', async () => {
    const w = await world();
    let sleeps = 0;
    w.page.look = () => (w.sleeps < 2 ? snap('in') : snap('loading'));
    w.onSleep = () => {
      sleeps += 1;
    };
    await run(w);
    expect(last(w)).toMatchObject({ state: 'FAILED', reasonCode: 'BROWSER_CRASHED' });
    expect(w.launches).toBe(3);
    expect(operations().filter((o) => o === 'session.rejoin_failed')).toHaveLength(2);
    expect(sleeps).toBeGreaterThan(5);
  });
});

describe('the session as the portal asks about it', () => {
  it('shows its state while it runs, and counts the parts that are complete', async () => {
    const w = await world();
    sequence(w, ['in']);
    const session = new MeetingSession(spec(), w.dir, w.deps);
    const seen: unknown[] = [];
    w.onSleep = async (n) => {
      if (n === 2) {
        await part(w.dir, 0, 2);
        await part(w.dir, 1, 1);
      }
      if (n === 3) {
        seen.push(await session.view());
        void session.leave();
      }
    };
    expect(await session.view()).toMatchObject({ state: 'LAUNCHING', segmentsTotal: 0, recordedSeconds: 0, admittedAt: null, endedAt: null, reasonCode: null });
    session.start();
    await session.done;
    expect(seen[0]).toMatchObject({ state: 'IN_MEETING', segmentsTotal: 1, participants: 2 });
    expect(typeof (seen[0] as { startedAt: string }).startedAt).toBe('string');
  });

  it('holds the audio of a part for the hours it was asked, and deletes it when told to', async () => {
    const w = await world();
    sequence(w, ['in']);
    const session = new MeetingSession(spec({ audioRetentionHours: 2 }), w.dir, w.deps);
    w.onSleep = async (n) => {
      if (n === 2) await part(w.dir, 0, 2);
      if (n === 3) void session.leave();
    };
    session.start();
    await session.done;
    await session.flush();
    expect(segments(w)[0]).toMatchObject({ audioKept: true });
    expect(await readdir(w.dir)).toEqual(['seg0000.wav']);
    await session.deleteSegment(0);
    expect(await readdir(w.dir)).toEqual([]);
    await session.housekeeping();
    expect(w.channel.retried).toBe(1);
    await session.close();
  });
});
