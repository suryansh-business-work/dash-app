import { EventEmitter } from 'node:events';
import { existsSync, readFileSync } from 'node:fs';
import { describe, expect, it, vi } from 'vitest';
import { inputCounter } from './system/counter.ts';
import { signedIn, WORK, world as emptyWorld, type World } from './test/world.ts';

// What the app promises to the person who uses it. Each promise is tested through the whole app, with a fake computer
// and a fake server: nothing is recorded, and nothing of the real machine is touched.

const SHOTS = { settings: { screenshots: { perInterval: 10 } } };

/** Nothing was looked at, counted, photographed, located or sent. */
function nothingHappened({ machine, server, files }: World): void {
  expect(machine.counter.start).not.toHaveBeenCalled();
  for (const look of [machine.front, machine.pictures, machine.locate]) expect(look).not.toHaveBeenCalled();
  expect([...server.to('sync'), ...server.to('screenshots'), ...server.to('locations')]).toEqual([]);
  expect(files().filter((file) => file.includes('queue'))).toEqual([]);
}

describe('nothing is recorded', () => {
  it('before somebody signed in', async () => {
    const world = emptyWorld();
    expect(() => world.tracker.desk).toThrow('signed out');
    await world.minutes(3);
    nothingHappened(world);
  });

  it('before the consent, whatever the window or the schedule asks for', async () => {
    const schedule = { enabled: true, start: '00:00', stop: '23:59' };
    const location = { enabled: true };
    const world = await signedIn({ heartbeat: { consent: { accepted: false }, settings: { schedule, location, screenshots: { perInterval: 10 } } } });
    await expect(world.tracker.desk.start(WORK)).rejects.toMatchObject({ code: 'consent' });
    await expect(world.tracker.desk.resume()).rejects.toMatchObject({ code: 'consent' });
    await world.minutes(12);
    nothingHappened(world);
  });

  it('after the consent was withdrawn: the session ends first', async () => {
    const world = await signedIn({ heartbeat: SHOTS });
    await world.tracker.desk.start(WORK);
    await world.minutes(2);
    world.server.answers['consent'] = () => ({ body: { version: 'c1', accepted: false, acceptedAt: null } });
    world.server.heartbeat = { consent: { accepted: false } };
    await world.tracker.answerConsent('c1', 'withdraw', '');
    expect(world.recording().state).toBe('stopped');
    await world.pass(5000);
    const { pictures, front, counter } = world.machine;
    const before = [pictures, front, counter.start].map((call) => call.mock.calls.length);
    await world.minutes(12);
    expect([pictures, front, counter.start].map((call) => call.mock.calls.length)).toEqual(before);
    expect(world.server.sessions().at(-1)).toMatchObject({ endReason: 'other' });
  });

  it.each(['person', 'locked'] as const)('while it is paused (%s)', async (why) => {
    const world = await signedIn({ heartbeat: { settings: { screenshots: { perInterval: 10 }, location: { enabled: true, everyMinutes: 1 } } } });
    const { machine, at, tracker, server } = world;
    await tracker.desk.start(WORK);
    await world.minutes(2);
    if (why === 'person') tracker.desk.recorder.pause('person');
    else at.locked = true;
    await world.pass(1000);
    const calls = () => [machine.front, machine.pictures, machine.locate].map((call) => call.mock.calls.length);
    const [before, stops] = [calls(), machine.counter.stop.mock.calls.length];
    Object.assign(at, { keys: 500, clicks: 500 });
    await world.minutes(12);
    expect(calls()).toEqual(before);
    expect(stops).toBe(1);
    at.locked = false;
    tracker.desk.stopByHand();
    await world.pass(3000);
    const intervals = server.to('sync').flatMap(({ intervals: sent }) => sent as { keys: number; endedAt: number }[]);
    expect(intervals.every(({ keys, endedAt }) => keys === 0 && endedAt <= at.now - 12 * 60_000)).toBe(true);
  });
});

describe('what is recorded', () => {
  it('holds counts, and never which key it was', async () => {
    const world = await signedIn();
    // The real counter on a fake keyboard, which tells its listeners the key, as the native module does.
    const keyboard = new EventEmitter();
    Object.assign(world.machine.counter, inputCounter(world.log, () => Object.assign(keyboard, { start: vi.fn(), stop: vi.fn() })));
    await world.tracker.desk.start(WORK);
    for (const key of 'correct horse battery') keyboard.emit('keyup', { keycode: key.charCodeAt(0), rawcode: key, keyChar: key });
    keyboard.emit('mousedown', { x: 12_345, y: 54_321 });
    await world.minutes(10);
    const [interval] = world.server.to('sync').flatMap(({ intervals }) => intervals as object[]);
    expect(interval).toMatchObject({ keys: 21, clicks: 1 });
    expect(Object.keys(interval!).toSorted()).toEqual(['activeMs', 'apps', 'clicks', 'endedAt', 'id', 'idleMs', 'keys', 'session', 'startedAt']);
    const traces = world.traces();
    expect(traces).not.toMatch(/keycode|rawcode|keyChar|12345|54321/i);
  });

  it('holds no window titles when the organization does not ask for them, and no log ever does', async () => {
    const world = await signedIn({ heartbeat: { settings: { windowTitles: false } } });
    await world.tracker.desk.start(WORK);
    await world.minutes(11);
    expect(world.machine.front.mock.calls.every(([titles]) => !titles)).toBe(true);
    expect(world.traces()).not.toContain('Secret plan');
    const open = await signedIn();
    await open.tracker.desk.start(WORK);
    await open.minutes(11);
    expect(JSON.stringify(open.server.to('sync'))).toContain('Secret plan');
    expect(JSON.stringify(open.log.mock.calls)).not.toContain('Secret plan');
  });

  it('shows every screenshot to the person, and keeps no file after sending it', async () => {
    const world = await signedIn({ heartbeat: { settings: { screenshots: { perInterval: 1 } } } });
    const { tracker, server, machine, at } = world;
    server.answers['screenshots'] = () => 'offline';
    await tracker.desk.start(WORK);
    await world.minutes(6);
    expect(machine.pictures).toHaveBeenCalledTimes(1);
    expect(machine.notify).toHaveBeenCalledWith('Screenshot taken', 'One picture of your screen was taken.', true);
    expect(tracker.snapshot()).toMatchObject({ waiting: { screenshots: 1 }, recording: { lastShotAt: at.now - 60_000 } });
    const pictures = () => world.files().filter((file) => readFileSync(file).equals(Buffer.from([1, 2, 3])));
    const [file] = pictures();
    expect(file).toBeDefined();
    delete server.answers['screenshots'];
    await world.minutes(6);
    expect(world.shots().at(-1)).toMatchObject({ screen: 1, size: 3, webcam: false, blurred: false, thumb: 'BA==' });
    expect([pictures(), existsSync(file!), tracker.snapshot().waiting.screenshots]).toEqual([[], false, 0]);
  });

  it('asks for the camera and the place only when they are switched on', async () => {
    const off = await signedIn({ heartbeat: SHOTS });
    await off.tracker.desk.start(WORK);
    await off.minutes(2);
    expect(off.machine.pictures).toHaveBeenCalledWith(expect.anything(), null);
    expect(off.machine.locate).not.toHaveBeenCalled();
    const on = await signedIn({ heartbeat: { settings: { screenshots: { perInterval: 10 }, webcam: { enabled: true, corner: 'top-left' }, location: { enabled: true } } } });
    await on.tracker.desk.start(WORK);
    await on.minutes(6);
    expect(on.machine.pictures).toHaveBeenCalledWith(expect.anything(), 'top-left');
    expect(on.server.to('locations').flatMap(({ items }) => items)).toMatchObject([{ latitude: 1, longitude: 2, accuracy: 3 }]);
  });

  it.each(['pause', 'stop', 'lock'])('throws a picture away when the person was faster (%s)', async (how) => {
    const world = await signedIn({ heartbeat: SHOTS });
    const { at, machine, tracker, server } = world;
    const slow = Promise.withResolvers<typeof at.pictures>();
    machine.pictures.mockReturnValue(slow.promise);
    await tracker.desk.start(WORK);
    await world.pass(31_000);
    expect(machine.pictures).toHaveBeenCalledTimes(1);
    if (how === 'pause') tracker.desk.recorder.pause('person');
    if (how === 'stop') tracker.desk.stopByHand();
    if (how === 'lock') at.locked = true;
    slow.resolve(at.pictures);
    await world.pass(2000);
    expect(server.to('screenshots')).toEqual([]);
    expect(machine.notify).not.toHaveBeenCalledWith('Screenshot taken', expect.anything(), expect.anything());
  });

  it('keeps the sign-in out of every file and log', async () => {
    const world = await signedIn({ vault: { available: () => false, seal: vi.fn(), open: vi.fn() } });
    await world.tracker.desk.start(WORK);
    await world.minutes(1);
    expect(world.traces()).not.toContain('dtk_secret');
    expect(world.tracker.snapshot().keyStore).toBe(false);
  });
});
