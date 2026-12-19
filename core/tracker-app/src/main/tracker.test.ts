import { readFileSync } from 'node:fs';
import { describe, expect, it, vi } from 'vitest';
import { ApiError } from './api/errors.ts';
import { START } from './test/answers.ts';
import { settle } from './test/temp.ts';
import { signedIn, WHO, WORK, world, type World } from './test/world.ts';

const HOUR = 3_600_000;

const offline = ({ server }: World, ...paths: string[]) => {
  for (const path of paths) server.answers[path] = () => 'offline';
};

describe('signing in', () => {
  it('begins at the sign-in page and ends in the app', async () => {
    const { tracker, connect, server, files } = world();
    expect(tracker.snapshot()).toMatchObject({
      phase: 'signed-out', account: null, version: '1.0.0', platform: 'win32', mayRecord: { ok: false, code: 'signed-out' }, recording: { state: 'stopped' },
      waiting: { intervals: 0, screenshots: 0 }, today: null, presence: null, notices: [], unread: 0, serverOffsetMs: 0, lastSentAt: null, diskFull: false,
    });
    await connect();
    expect(tracker.snapshot()).toMatchObject({ phase: 'ready', account: { person: WHO.person, org: WHO.org }, prefs: { login: 'acme' }, consent: { version: 'c1' } });
    expect(server.to('pair')[0]!['device']).toMatchObject({ name: 'DESK', appVersion: '1.0.0', machineId: expect.stringMatching(/^[0-9a-f-]{36}$/) });
    expect(files().some((file) => readFileSync(file, 'utf8').includes('sealed:dtk_secret'))).toBe(true);
  });

  it('is still signed in after a restart, and the installation keeps its random name', async () => {
    const first = await signedIn();
    const machineId = async () => {
      const again = world({ dir: first.dir, now: first.at.now });
      expect(again.tracker.signedIn).toEqual(WHO);
      await again.minutes(1);
      return (again.server.to('heartbeat')[0]!['device'] as { machineId: string }).machineId;
    };
    const name = await machineId();
    expect(name).toMatch(/^[0-9a-f-]{36}$/);
    expect(await machineId()).toBe(name);
  });

  it('asks for the consent and then lets the person in', async () => {
    const { tracker, server } = await signedIn({ heartbeat: { consent: { accepted: false } } });
    expect(tracker.snapshot().phase).toBe('consent');
    server.answers['consent'] = () => ({ body: { accepted: true, acceptedAt: 5 } });
    server.heartbeat = {};
    await tracker.answerConsent('c1', 'accept', 'Ana Silva');
    expect(server.to('consent')).toEqual([{ version: 'c1', answer: 'accept', name: 'Ana Silva' }]);
    expect(tracker.snapshot().phase).toBe('ready');
  });

  it('signs out who does not agree, after the server heard it', async () => {
    const { tracker, server, log, files } = await signedIn({ heartbeat: { consent: { accepted: false } } });
    server.answers['consent'] = () => 'offline';
    await expect(tracker.answerConsent('c1', 'decline', '')).rejects.toMatchObject({ code: 'offline' });
    expect(tracker.snapshot().phase).toBe('consent');
    server.answers['consent'] = () => ({ body: { accepted: false, acceptedAt: null } });
    await tracker.answerConsent('c1', 'decline', '');
    expect(server.calls.slice(-2)).toMatchObject([{ path: 'consent', body: { version: 'c1', answer: 'decline' } }, { path: 'sign-out' }]);
    expect(tracker.snapshot()).toMatchObject({ phase: 'signed-out', signedOut: expect.stringMatching(/^You did not agree/), consent: null });
    expect(log).toHaveBeenCalledWith('signed-out', { byServer: false });
    expect(files().filter((file) => /account/.test(file))).toEqual([]);
  });

  it('asks for the name as soon as the organization wants one', async () => {
    const { tracker, server } = await signedIn({ heartbeat: { consent: { accepted: false } } });
    server.answers['consent'] = () => ({ status: 422, body: { error: 'Check the highlighted fields.', code: 'invalid', fields: { name: 'Type your full name.' } } });
    server.heartbeat = { consent: { accepted: false }, settings: { consentName: true } };
    await expect(tracker.answerConsent('c1', 'accept', '')).rejects.toMatchObject({ status: 422 });
    expect(tracker.snapshot()).toMatchObject({ phase: 'consent', settings: { consentName: true } });
  });

  it('shows the new text when the old one was accepted too late', async () => {
    const { tracker, server } = await signedIn({ heartbeat: { consent: { accepted: false } } });
    const changed = { status: 409, body: { error: 'The text changed.', code: 'consent-changed' } };
    server.answers['consent'] = ({ version }) => (version ? changed : { body: { version: 'c2', title: 'New', text: '', facts: [], accepted: false, acceptedAt: null } });
    await expect(tracker.answerConsent('c1', 'accept', '')).rejects.toMatchObject({ status: 409 });
    expect(tracker.snapshot().consent!.version).toBe('c2');
    server.answers['consent'] = () => 'offline';
    await expect(tracker.answerConsent('c2', 'accept', '')).rejects.toMatchObject({ code: 'offline' });
  });
});

describe('signing out', () => {
  it('sends what waits first, then tells the server, then forgets everything', async () => {
    const { tracker, server, pass, files } = await signedIn();
    await tracker.desk.start(WORK);
    await pass(60_000);
    tracker.closing = true;
    await tracker.signOut();
    expect(server.calls.map(({ path }) => path).slice(-2)).toEqual(['sync', 'sign-out']);
    expect(server.sessions()).toMatchObject([{ endReason: 'stopped' }]);
    expect(tracker.snapshot()).toMatchObject({ phase: 'signed-out', signedOut: null, closing: false, consent: null, settings: null });
    expect(files().filter((file) => /account|queue/.test(file))).toEqual([]);
  });

  it('works without a network; the time waits for the same person', async () => {
    const first = await signedIn();
    await first.tracker.desk.start(WORK);
    await first.pass(60_000);
    offline(first, 'sync', 'sign-out', 'heartbeat');
    await first.tracker.signOut();
    expect(first.log).toHaveBeenCalledWith('sign-out.not-told', { reason: 'offline' });
    const again = world({ dir: first.dir, now: first.at.now + HOUR });
    await again.connect();
    await again.pass(1000);
    expect(again.server.sessions()).toMatchObject([{ endReason: 'stopped' }]);
    expect(again.server.to('sync').flatMap(({ intervals }) => intervals)).toHaveLength(1);
  });

  it('does not wait for ever for a slow server', async () => {
    const { tracker, pass } = await signedIn();
    await tracker.desk.start(WORK);
    await pass(2000);
    vi.spyOn(tracker.api, 'sync').mockReturnValue(Promise.withResolvers<never>().promise);
    vi.useFakeTimers({ toFake: ['setTimeout'] });
    const out = tracker.signOut();
    await settle();
    expect(tracker.signedIn).not.toBeNull();
    await vi.advanceTimersByTimeAsync(15_000);
    vi.useRealTimers();
    await out;
    expect(tracker.signedIn).toBeNull();
  });

  it('happens by itself when the server ends the sign-in, with its sentence', async () => {
    const { tracker, server, minutes, machine, told } = await signedIn();
    await tracker.desk.start(WORK);
    await minutes(1);
    server.answers['heartbeat'] = () => ({ status: 401, body: { error: 'Your access ended.', code: 'no-access' } });
    await minutes(1);
    expect(tracker.snapshot()).toMatchObject({ phase: 'signed-out', signedOut: 'Your access ended.' });
    expect(told()).toBe('told.signedOut');
    expect(machine.notify).toHaveBeenCalledWith('You were signed out, recording stopped', 'Your access ended.');
    tracker.signedOutBy(new ApiError(401, 'revoked', 'Once more.'));
    expect(tracker.snapshot().signedOut).toBe('Your access ended.');
  });

  it('also when sending finds it out, or the server tells it while the person signs out', async () => {
    const ended = () => ({ status: 401, body: {} });
    const { tracker, server, pass, told } = await signedIn();
    server.answers['sync'] = ended;
    tracker.desk.outbox.put('session', { id: 's', startedAt: START, endedAt: START + 1, endReason: 'other', ...WORK });
    tracker.desk.sender.nudge();
    await pass(1000);
    expect(tracker.snapshot()).toMatchObject({ phase: 'signed-out', signedOut: expect.stringMatching(/signed out/) });
    expect(told()).toBeUndefined();
    const other = await signedIn();
    other.server.answers['sync'] = ended;
    await other.tracker.desk.start(WORK);
    await other.tracker.signOut();
    expect(other.tracker.signedIn).toBeNull();
  });
});

describe('the answers of the server', () => {
  it('stops when it does not allow recording any more', async () => {
    const { tracker, server, minutes, recording, machine } = await signedIn();
    await tracker.desk.start(WORK);
    server.heartbeat = { mayRecord: { ok: false, code: 'no-access', message: 'Tracking is off for you.' } };
    await minutes(1);
    expect(recording().state).toBe('stopped');
    expect(machine.notify).toHaveBeenCalledWith('Recording stopped', 'Tracking is off for you.');
    server.heartbeat = {};
    await minutes(1);
    await tracker.desk.start(WORK);
    server.heartbeat = { consent: { accepted: false } };
    await minutes(1);
    expect(tracker.snapshot().told).toMatchObject({ key: 'told.refused', text: 'Recording stopped' });
  });

  it.each([['other-device', 'told.otherDevice'], ['lost', 'told.ended']])('stops when the session ended there (%s)', async (endReason, key) => {
    const { tracker, server, minutes, recording, told } = await signedIn();
    await tracker.desk.start(WORK);
    const id = tracker.desk.recorder.sessionId!;
    server.heartbeat = { session: { id: 'another', endedAt: 5, endReason } };
    await minutes(1);
    expect(recording().state).toBe('recording');
    server.heartbeat = { session: { id, endedAt: 5, endReason } };
    await minutes(1);
    expect([recording().state, told()]).toEqual(['stopped', key]);
  });

  it('follows the presence, the name and the link, and shows notices and messages once', async () => {
    const { tracker, server, minutes, machine, recording } = await signedIn();
    await tracker.desk.start(WORK);
    server.heartbeat = {
      presence: { state: 'meeting' }, unreadMessages: 2, notices: [{ id: 'n', title: 'Update tonight', text: 'At 8.', from: 'Lee', at: 1 }], person: { name: 'Ana S.' }, org: { login: 'acme-two' },
    };
    await minutes(2);
    expect(recording().pause).toBe('presence');
    for (const title of ['Update tonight', 'You have a new message']) expect(machine.notify.mock.calls.filter(([given]) => given === title)).toHaveLength(1);
    expect(tracker.snapshot()).toMatchObject({ account: { person: { name: 'Ana S.' } }, prefs: { login: 'acme-two' }, unread: 2 });
  });

  it('looks for an update as soon as the server knows of one', async () => {
    const { server, minutes, pass } = await signedIn();
    await minutes(1);
    const before = server.to('update').length;
    server.heartbeat = { update: { available: true, version: '2.0.0', required: true } };
    await minutes(1);
    await pass(1000);
    expect(server.to('update').length).toBe(before + 1);
    const known = { available: true, required: true, version: '2.0.0' };
    server.answers['update'] = () => ({ body: { ...known, minimumVersion: null, notes: null, publishedAt: 1, file: null, downloadsUrl: '' } });
    await minutes(1);
    await pass(1000);
    expect(server.to('update').length).toBe(before + 2);
    await minutes(2);
    expect(server.to('update').length).toBe(before + 2);
  });

  it('downloads the update by itself unless the person switched that off', async () => {
    for (const autoUpdate of [true, false]) {
      const { server, tracker, pass } = world();
      const file = { name: 'a.exe', url: 'https://downloads.test/a.exe', size: 1, sha256: 'x', arch: 'x64' };
      tracker.setPrefs({ autoUpdate });
      server.answers['update'] = () => ({ body: { available: true, required: false, version: '2.0.0', minimumVersion: null, notes: null, publishedAt: 1, file, downloadsUrl: '' } });
      await pass(1000);
      expect(server.calls.some(({ path }) => path === file.url)).toBe(autoUpdate);
    }
  });
});

describe('time', () => {
  it('moves everything when somebody changes the clock, and loses no time', async () => {
    const { tracker, at, pass, minutes, server, log, recording } = await signedIn();
    await tracker.desk.start(WORK);
    await minutes(12);
    at.now += 5 * HOUR;
    await pass(1000);
    expect(log).toHaveBeenCalledWith('clock.changed', { seconds: 18_000 });
    expect(recording()).toMatchObject({ state: 'recording', startedAt: at.now - 12 * 60_000 - 1000 });
    tracker.desk.stopByHand();
    await pass(1000);
    const [session] = server.sessions();
    expect(session!.endedAt! - session!.startedAt).toBe(12 * 60_000 + 1000);
    const out = world();
    out.at.now += HOUR;
    await out.pass(1000);
    expect(out.log).toHaveBeenCalledWith('clock.changed', { seconds: 3600 });
  });

  it('pauses when the computer slept, at the last moment it was awake', async () => {
    const { tracker, at, pass, server, recording, told } = await signedIn();
    await tracker.desk.start(WORK);
    await pass(60_000);
    const last = at.now;
    Object.assign(at, { now: at.now + 8 * HOUR, mono: at.mono + 8 * HOUR });
    await pass(1000);
    expect([recording().pause, told()]).toEqual(['sleep', 'told.paused']);
    tracker.desk.stopByHand();
    await pass(1000);
    expect(server.sessions()).toMatchObject([{ endedAt: last, endReason: 'sleep' }]);
    const out = world();
    out.at.now += HOUR;
    out.at.mono += HOUR;
    await out.pass(1000);
    expect(out.recording().state).toBe('stopped');
  });

  it('pauses at once when the system says that it goes to sleep', async () => {
    const { tracker, recording } = await signedIn();
    await tracker.desk.start(WORK);
    tracker.sleep();
    expect(recording().pause).toBe('sleep');
    tracker.sleep();
    expect(recording().pause).toBe('sleep');
    const out = world();
    out.tracker.sleep();
    expect(out.recording().state).toBe('stopped');
  });

  it('asks and sends at once when the network is back', async () => {
    const made = await signedIn();
    const { tracker, at, server, pass } = made;
    at.online = false;
    offline(made, 'sync');
    await tracker.desk.start(WORK);
    await pass(3000);
    expect(tracker.snapshot().online).toBe(false);
    delete server.answers['sync'];
    const beats = server.to('heartbeat').length;
    at.online = true;
    await pass(1000);
    expect([server.to('heartbeat').length, server.sessions().length]).toEqual([beats + 1, 1]);
    const out = world();
    out.at.online = false;
    await out.pass(1000);
    out.at.online = true;
    await out.pass(1000);
    expect(out.server.to('heartbeat')).toEqual([]);
  });

  it('deletes after a week what nobody came back for', async () => {
    const first = await signedIn();
    offline(first, 'sync', 'sign-out', 'heartbeat');
    await first.tracker.desk.start(WORK);
    await first.tracker.signOut();
    const queues = (made: World) => made.files().filter((file) => file.includes('queue'));
    expect(queues(first)).not.toEqual([]);
    const later = world({ dir: first.dir, now: first.at.now + 8 * 24 * HOUR });
    await later.pass(1000);
    expect(queues(later)).toEqual([]);
  });

  it('adds what the server does not know yet to the numbers of today', async () => {
    const made = await signedIn({ heartbeat: { today: { activeMs: HOUR } } });
    const { tracker, pass } = made;
    offline(made, 'sync');
    await tracker.desk.start(WORK);
    await pass(11 * 60_000);
    expect(tracker.today).toMatchObject({ activeMs: HOUR + 11 * 60_000, idleMs: 0 });
    const yesterday = { startedAt: START - 10 * HOUR, endedAt: START - 9 * HOUR, activeMs: HOUR };
    tracker.desk.outbox.put('interval', { id: 'old', session: 's', ...yesterday, idleMs: 0, keys: 0, clicks: 0, apps: [] });
    expect(tracker.today!.activeMs).toBe(HOUR + 11 * 60_000);
  });
});

describe('the end of the app', () => {
  it('closes the session and sends it', async () => {
    const { tracker, server, pass } = await signedIn();
    await tracker.desk.start(WORK);
    await pass(5000);
    await tracker.quit();
    expect(server.sessions()).toMatchObject([{ endReason: 'quit' }]);
    const out = world();
    await out.tracker.quit();
    expect(out.server.calls).toEqual([]);
  });
});

describe('small things', () => {
  it('remembers what the person chose', async () => {
    const { tracker, machine, dir, at } = await signedIn();
    expect(tracker.prefs).toEqual({ theme: 'system', sound: true, openAtLogin: false, login: 'acme', progress: 'bar', background: true, autoUpdate: true, opacity: 100 });
    tracker.setPrefs({ theme: 'dark' });
    expect(machine.setOpenAtLogin).not.toHaveBeenCalled();
    tracker.setPrefs({ openAtLogin: true });
    expect(machine.setOpenAtLogin).toHaveBeenCalledWith(true);
    expect(world({ dir, now: at.now }).tracker.prefs).toMatchObject({ theme: 'dark', openAtLogin: true });
  });

  it('says once where the app is when its window is closed', () => {
    const { tracker, machine } = world();
    tracker.tellHidden();
    tracker.tellHidden();
    expect(machine.notify.mock.calls).toEqual([['The app is still open', expect.any(String)]]);
  });

  it('checks the permissions again when asked, once the settings are known', async () => {
    const { tracker, at } = await signedIn();
    at.permissions = [{ kind: 'screen', state: 'missing' }];
    expect(tracker.snapshot().permissions).toEqual([]);
    tracker.checkPermissions();
    expect(tracker.snapshot().permissions).toEqual([{ kind: 'screen', state: 'missing' }]);
    const out = world();
    out.at.permissions = at.permissions;
    out.tracker.checkPermissions();
    expect(out.tracker.snapshot().permissions).toEqual([]);
  });

  it('keeps the link the person typed when the organization has none of its own', async () => {
    const { tracker, server, minutes } = await signedIn();
    server.heartbeat = { org: { login: '' } };
    await minutes(1);
    expect(tracker.prefs.login).toBe('acme');
  });
});
