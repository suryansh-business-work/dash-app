import { randomUUID } from 'node:crypto';
import { describe, expect, it, vi } from 'vitest';
import type { Day } from '../shared/api.ts';
import type { Command } from '../shared/commands.ts';
import { commandRunner } from './commands.ts';
import { addresses, LIVE } from './env.ts';
import { signedIn, WORK, world, type World } from './test/world.ts';

type Ask = [Command, unknown?];

function runner(made: World) {
  const shell = { quit: vi.fn(), hide: vi.fn() };
  const onState = vi.fn();
  const call = commandRunner({ tracker: made.tracker, machine: made.machine, shell, log: made.log, trackerUrl: LIVE.tracker, onState });
  return { call, shell, onState, opened: () => made.machine.openUrl.mock.calls.map(([url]) => url) };
}

const ready = async (options: Parameters<typeof world>[0] = {}) => {
  const made = await signedIn(options);
  return { ...made, ...runner(made) };
};

const done = { ok: true, value: undefined };
const september = { from: '2026-09-01', to: '2026-09-30' };
const claimOf = (id: string) => ({ id, day: '2026-09-01', from: '', minutes: 30, reason: 'meeting', project: null, task: null, note: 'Client call' });

describe('what a window may ask', () => {
  it('refuses unknown names and payloads that do not fit, and does nothing', async () => {
    const { call, tracker, log, onState } = await ready();
    const wrong: [unknown, unknown?][] = [
      ['rm -rf'], [null], ['constructor'], ['record.start'], ['record.start', { ...WORK, more: 1 }], ['record.pause', {}], ['open', { what: 'https://evil.test' }], ['time.day', { day: '../../x' }],
      ['prefs.set', { opacity: 5 }], ['shot.picture', { id: '../day', size: 'thumb' }], ['place.open', { latitude: 91, longitude: 0 }],
    ];
    for (const [command, payload] of wrong) await expect(call(command, payload)).resolves.toMatchObject({ ok: false, error: { code: 'bad-request' } });
    expect(tracker.busy).toBe(false);
    expect(log).toHaveBeenCalledWith('command.refused', { command: 'unknown' });
    expect(log).toHaveBeenCalledWith('command.refused', { command: 'time.day' });
    expect(onState).not.toHaveBeenCalled();
  });

  it('answers the state', async () => {
    const { call, tracker, onState } = await ready();
    expect(await call('state', undefined)).toEqual({ ok: true, value: tracker.snapshot() });
    expect(onState).not.toHaveBeenCalled();
  });

  it('records, pauses, goes on and stops', async () => {
    const { call, recording, onState } = await ready();
    const states = [];
    for (const [command, payload] of [['record.start', WORK], ['record.pause'], ['record.resume'], ['record.stop']] satisfies Ask[]) {
      expect(await call(command, payload)).toEqual(done);
      states.push(recording().state);
    }
    expect(states).toEqual(['recording', 'paused', 'recording', 'stopped']);
    expect(onState).toHaveBeenCalledTimes(4);
  });

  it('gives the reason of a refusal in words for the person', async () => {
    const { call, at, server, tracker, onState } = await ready();
    at.locked = true;
    expect(await call('record.start', WORK)).toMatchObject({ ok: false, error: { code: 'locked', message: 'The screen is locked. Nothing is recorded.' } });
    server.answers['claims'] = () => ({ status: 400, body: { error: 'Check the form.', code: 'invalid', fields: { day: 'That is too long ago.' } } });
    expect(await call('claims.add', claimOf(randomUUID()))).toMatchObject({ error: { code: 'invalid', fields: { day: 'That is too long ago.' } } });
    server.answers['days'] = () => ({ status: 401, body: { error: 'Signed out.', code: 'revoked' } });
    expect(await call('time.days', september)).toMatchObject({ ok: false });
    expect([tracker.signedIn, onState.mock.calls.length]).toEqual([null, 3]);
    expect(await call('record.pause', undefined)).toMatchObject({ error: { code: 'signed-out' } });
  });

  it('passes the simple ones on to the server', async () => {
    const { call, server } = await ready();
    const id = randomUUID();
    server.answers['claims'] = () => ({ body: { claims: [{ id }] } });
    server.answers['days'] = () => ({ body: { days: [] } });
    server.answers['day'] = () => ({ body: { sessions: [] } });
    server.answers['earnings'] = () => ({ body: { currency: 'EUR', rate: null } });
    server.answers['messages'] = () => ({ body: { messages: [], unread: 1 } });
    server.answers['messages/read'] = () => ({ body: { unread: 0 } });
    const asks: [Command, unknown, unknown][] = [
      ['time.days', september, { days: [] }], ['time.day', { day: '2026-09-01' }, { sessions: [] }], ['claims.list', undefined, [{ id }]], ['messages.list', undefined, { messages: [], unread: 1 }],
      ['shot.last', undefined, null], ['earnings', undefined, { currency: 'EUR', rate: null }],
    ];
    for (const [command, payload, value] of asks) expect(await call(command, payload)).toEqual({ ok: true, value });
    const orders: Ask[] = [
      ['claims.add', claimOf(id)], ['claims.withdraw', { id }], ['shot.delete', { id }], ['messages.send', { id, text: 'Hello' }], ['messages.read', { upTo: 5 }], ['presence.set', { state: 'lunch', note: '' }],
      ['timeZone.set', { timeZone: 'Asia/Kolkata' }], ['consent.answer', { version: 'c1', answer: 'accept', name: 'Ana Silva' }],
    ];
    for (const [command, payload] of orders) expect(await call(command, payload)).toEqual(done);
    const asked = server.calls.map(({ path }) => path);
    for (const path of [`claims/${id}/withdraw`, `screenshots/${id}/delete`, 'messages/read', 'presence', 'consent']) expect(asked).toContain(path);
    expect(server.to('time-zone')).toEqual([{ timeZone: 'Asia/Kolkata' }]);
  });

  it('saves the days as a file for a spreadsheet, without formulas', async () => {
    const { call, server, machine } = await ready();
    const day: Day = { day: '2026-09-01', status: 'holiday', targetMs: 0, activeMs: 5_400_000, offComputerMs: 1_800_000, workedMs: 7_200_000, idleMs: 60_000, activity: 98, name: '=HYPERLINK("x")' };
    server.answers['days'] = () => ({ body: { days: [day, { ...day, day: '2026-09-02', status: 'done', name: null, activity: null }] } });
    expect(await call('time.save', september)).toEqual({ ok: true, value: true });
    const [name, text] = machine.saveFile.mock.calls[0]!;
    expect(name).toBe('2026-09-01_2026-09-30.csv');
    expect(text.split('\r\n')).toEqual([
      '\uFEFF"Day","Status","Name","Worked (h:mm)","Target (h:mm)","Active (h:mm)","Off-computer (h:mm)","Idle (h:mm)","Activity (%)"',
      `"2026-09-01","Holiday","'=HYPERLINK(""x"")","2:00","0:00","1:30","0:30","0:01","98"`,
      '"2026-09-02","Target reached","","2:00","0:00","1:30","0:30","0:01",""', '',
    ]);
  });

  it('marks the attendance, with the place when the computer knows it, and asks at once whether it may record', async () => {
    const { call, server, at, machine } = await ready();
    const day = { asked: true, marked: false };
    server.answers['attendance'] = () => ({ body: day });
    expect(await call('attendance.get', undefined)).toEqual({ ok: true, value: day });
    const mark = { status: 'remote', note: '', place: false };
    server.calls = [];
    expect(await call('attendance.mark', mark)).toEqual({ ok: true, value: { placed: false } });
    expect(machine.locate).not.toHaveBeenCalled();
    expect(server.calls.map(({ path }) => path)).toEqual(['attendance', 'heartbeat']);
    expect(await call('attendance.mark', { ...mark, place: true })).toEqual({ ok: true, value: { placed: true } });
    at.fix = null;
    expect(await call('attendance.mark', { ...mark, place: true })).toEqual({ ok: true, value: { placed: false } });
    const [without, placed, unknown] = server.to('attendance');
    expect([without, unknown]).toEqual([{ status: 'remote', note: '' }, { status: 'remote', note: '' }]);
    expect(placed).toEqual({ status: 'remote', note: '', place: { latitude: 1, longitude: 2, accuracy: 3 } });
  });

  it('gives the pictures and places of the person, and opens a map in the browser', async () => {
    const { call, server, tracker, opened, files } = await ready();
    const id = randomUUID();
    vi.spyOn(tracker.api, 'picture').mockResolvedValue({ type: 'image/webp', bytes: Buffer.from([1, 2, 3]) });
    const before = files();
    expect(await call('shot.picture', { id, size: 'thumb' })).toEqual({ ok: true, value: 'data:image/webp;base64,AQID' });
    await call('shot.picture', { id, size: 'full' });
    expect(vi.mocked(tracker.api.picture).mock.calls).toEqual([[id, true], [id, false]]);
    expect(files()).toEqual(before);
    server.answers['locations'] = () => ({ body: { day: '2026-09-21', places: [{ id }] } });
    server.answers['notices'] = () => ({ body: { notices: [{ id }] } });
    expect(await call('places.list', { day: '2026-09-21' })).toEqual({ ok: true, value: [{ id }] });
    expect(await call('notices.list', { before: null })).toEqual({ ok: true, value: [{ id }] });
    await call('place.open', { latitude: 38.72, longitude: -9.14 });
    expect(opened().slice(-1)).toEqual(['https://www.openstreetmap.org/?mlat=38.72&mlon=-9.14#map=16/38.72/-9.14']);
  });

  it('puts a notice away once the server knows', async () => {
    const { call, tracker, server } = await ready({ heartbeat: { notices: [{ id: 'n/1', title: 'T', text: '', from: 'Lee', at: 1 }] } });
    await call('notice.seen', { id: 'n/1' });
    expect([tracker.snapshot().notices, server.calls.at(-1)!.path]).toEqual([[], 'notices/n%2F1/seen']);
  });

  it('changes the choices of the person and opens the settings of the system', async () => {
    const { call, tracker, machine, at } = await ready();
    await call('prefs.set', { theme: 'dark', progress: 'ring', background: false, autoUpdate: false, opacity: 90 });
    expect(tracker.prefs).toMatchObject({ theme: 'dark', progress: 'ring', background: false, autoUpdate: false, opacity: 90 });
    at.permissions = [{ kind: 'screen', state: 'granted' }];
    await call('permission.open', { kind: 'screen' });
    expect(machine.openPermission).toHaveBeenCalledWith('screen');
    expect(tracker.snapshot().permissions).toHaveLength(1);
    at.permissions = [];
    await call('permission.check', undefined);
    expect(tracker.snapshot().permissions).toEqual([]);
  });

  it('signs out', async () => {
    const { call, tracker } = await ready();
    await call('signOut', undefined);
    expect(tracker.signedIn).toBeNull();
  });
});

describe('before signing in', () => {
  it('finds the login page, remembers the link, and signs in with it', async () => {
    const made = world();
    const { call, opened } = runner(made);
    const { tracker, server } = made;
    server.answers['https://app.dashapp.cloud/api/login-pages/acme'] = () => ({ body: { imageUrl: null, imageDarkUrl: null, imageAlt: '', imageSide: 'left', panelTitle: '', panelText: '', support: 'help@acme.example' } });
    server.answers['pair'] = () => ({ body: { pairId: 'p', userCode: 'BCDF-2345', verifyUrl: 'https://app.dashapp.cloud/v', portalUrl: 'https://tracker.dashapp.cloud/connect', expiresAt: 0, expiresInSeconds: 600, pollSeconds: 3 } });
    await call('open', { what: 'support' });
    expect(opened()).toEqual([]);
    expect(await call('look.find', { link: 'acme' })).toEqual(done);
    expect(tracker.prefs.login).toBe('acme');
    for (const what of ['portal', 'myTime']) await call('open', { what });
    await call('signIn.start', undefined);
    expect(server.to('pair')).toMatchObject([{ login: 'acme' }]);
    for (const what of ['support', 'verify', 'portal', 'downloads']) await call('open', { what });
    await call('signIn.openAgain', undefined);
    const [portal, verify] = ['https://tracker.dashapp.cloud', 'https://app.dashapp.cloud/v'];
    expect(opened()).toEqual([portal, `${portal}/my-time`, verify, 'mailto:help@acme.example', verify, `${portal}/connect`, `${portal}/downloads`, verify]);
    await call('signIn.cancel', undefined);
    expect(tracker.signIn.state).toBeNull();
  });
});

describe('updates and closing', () => {
  it('quits after the installer was started, not before', async () => {
    const { call, tracker, shell, opened } = await ready();
    await call('update.check', undefined);
    await call('update.download', undefined);
    for (const what of ['downloads', 'myTime']) await call('open', { what });
    expect(opened().slice(-2)).toEqual(['https://tracker.test/downloads', 'https://tracker.dashapp.cloud/my-time']);
    await call('update.install', undefined);
    expect(shell.quit).not.toHaveBeenCalled();
    vi.spyOn(tracker.updater, 'install').mockResolvedValue(true);
    await call('update.install', undefined);
    expect(shell.quit).toHaveBeenCalledTimes(1);
  });

  it('asks what to do when the window is closed while time is recorded', async () => {
    const { call, tracker, shell } = await ready();
    const after = async (answer: string) => {
      tracker.closing = true;
      await call('closing.answer', { answer });
      return [tracker.closing, shell.hide.mock.calls.length, shell.quit.mock.calls.length];
    };
    expect(await after('stay')).toEqual([false, 0, 0]);
    expect(await after('background')).toEqual([false, 1, 0]);
    expect(await after('quit')).toEqual([false, 1, 1]);
  });
});

describe('the addresses', () => {
  it('are fixed in a built app, and free during development', () => {
    const env = { TRACKER_API_URL: 'http://a', TRACKER_SIGN_IN_URL: 'http://b' };
    expect(addresses(true, env)).toBe(LIVE);
    expect(addresses(false, env)).toEqual({ tracker: 'http://a', signIn: 'http://b' });
    expect(addresses(false, {})).toEqual({ tracker: 'http://localhost:9126', signIn: LIVE.signIn });
  });
});
