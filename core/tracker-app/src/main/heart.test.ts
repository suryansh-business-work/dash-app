import { describe, expect, it, vi } from 'vitest';
import type { HeartbeatAnswer } from '../shared/api.ts';
import type { DeviceApi } from './api/device.ts';
import { ApiError } from './api/errors.ts';
import { Heart } from './heart.ts';
import { heartbeatOf, START } from './test/answers.ts';
import { temp } from './test/temp.ts';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const CONSENT = { version: 'c1', title: 'T', text: '', facts: [], accepted: true, acceptedAt: 1 };

function setup(dir = temp()) {
  const at = { now: START, name: 'DESK' };
  const api = {
    heartbeat: vi.fn<DeviceApi['heartbeat']>(async () => heartbeatOf()), consent: vi.fn<DeviceApi['consent']>(async () => CONSENT),
    projects: vi.fn<DeviceApi['projects']>(async () => ({ version: 'p1', projects: [{ id: 'a', name: 'A', code: '', client: '', color: '', tasks: [] }], defaultProject: 'a' })),
  };
  const calls = { onAnswer: vi.fn(), onSignedOut: vi.fn(), onChange: vi.fn(), log: vi.fn() };
  const heart = new Heart({
    dir, api: api as unknown as DeviceApi, now: () => at.now, ...calls, body: () => ({ state: 'stopped', waiting: { intervals: 0, screenshots: 0 } }),
    facts: () => ({ name: at.name, platform: 'win32', appVersion: '1', machineId: 'm', osName: 'W', osVersion: '1', arch: 'x64' }),
  });
  return { at, api, heart, dir, ...calls };
}

describe('Heart', () => {
  it('asks every minute, and tells about the computer only when something changed', async () => {
    const { at, api, heart, onAnswer } = setup();
    expect([heart.answer, heart.today, heart.may]).toEqual([null, null, { ok: false, code: 'waiting', message: null }]);
    await heart.tick();
    at.now += 59_999;
    await heart.tick();
    expect(api.heartbeat).toHaveBeenCalledTimes(1);
    at.now += 1;
    await heart.tick();
    at.name = 'NEW';
    heart.soon();
    await heart.tick();
    expect(api.heartbeat.mock.calls.map(([body]) => body.device?.name)).toEqual(['DESK', undefined, 'NEW']);
    expect(onAnswer).toHaveBeenNthCalledWith(1, heartbeatOf(), null);
    expect(heart.may.ok).toBe(true);
  });

  it('loads the projects and the text of the consent only when they changed', async () => {
    const { api, heart } = setup();
    expect(heart.defaultProject).toBeNull();
    await heart.beat();
    await heart.beat();
    expect(heart.defaultProject).toBe('a');
    expect([api.consent.mock.calls.length, api.projects.mock.calls.length]).toEqual([1, 1]);
    expect([heart.consent, heart.projects[0]!.name]).toEqual([CONSENT, 'A']);
    api.heartbeat.mockResolvedValueOnce(heartbeatOf({ consent: { version: 'c2', accepted: false }, projectsVersion: 'p2' }));
    await heart.beat();
    expect([api.consent.mock.calls.length, api.projects.mock.calls.length]).toEqual([2, 2]);
    expect(heart.may).toEqual({ ok: false, code: 'consent', message: null });
    heart.setConsent({ accepted: true, acceptedAt: 5 });
    expect(heart.may.ok).toBe(true);
  });

  it('lets the server decide', async () => {
    const { api, heart } = setup();
    const no = { ok: false, code: 'update-required', message: 'Update the app.' };
    api.heartbeat.mockResolvedValueOnce(heartbeatOf({ mayRecord: no }));
    await heart.beat();
    expect(heart.may).toEqual(no);
  });

  it('allows 24 hours without the server and not a second more, also after a restart', async () => {
    const { at, api, heart, dir, log } = setup();
    await heart.beat();
    api.heartbeat.mockRejectedValue(new ApiError(0, 'offline'));
    at.now += DAY;
    await heart.tick();
    expect([heart.reached, heart.may.ok]).toEqual([false, true]);
    expect(log).toHaveBeenCalledWith('heartbeat.failed', { reason: 'offline' });
    const again = setup(dir);
    again.at.now = at.now + 1;
    expect(again.heart.may).toEqual({ ok: false, code: 'offline', message: null });
    at.now += 1;
    expect(heart.may.ok).toBe(false);
    api.heartbeat.mockResolvedValue(heartbeatOf());
    await heart.beat();
    expect([heart.reached, heart.may.ok]).toEqual([true, true]);
  });

  it('moves the 24 hours and the day with the clock of the computer', async () => {
    const { at, heart } = setup();
    await heart.beat();
    at.now += 100 * HOUR;
    heart.shift(100 * HOUR);
    expect(heart.may.ok).toBe(true);
    expect(heart.today!.endsAt).toBe(heartbeatOf().today.endsAt + 100 * HOUR);
    heart.clear();
    heart.shift(5);
    expect(heart.answer).toBeNull();
  });

  it('counts the day on the clock of this computer, and begins the next one at zero', async () => {
    const { at, api, heart } = setup();
    api.heartbeat.mockResolvedValue(heartbeatOf({ clockOffsetMs: HOUR, today: { activeMs: 5 * HOUR, present: true, dayOff: { kind: 'holiday', name: 'New Year' } } }));
    await heart.beat();
    const { endsAt } = heartbeatOf().today;
    expect(heart.today).toMatchObject({ day: '2026-09-21', endsAt: endsAt - HOUR, activeMs: 5 * HOUR });
    at.now = endsAt + 25 * HOUR;
    expect(heart.today).toMatchObject({ day: '2026-09-23', endsAt: endsAt - HOUR + 2 * DAY, activeMs: 0, targetMs: 28_800_000, present: false, dayOff: null });
    heart.setToday(heartbeatOf({ today: { activeMs: 7 } }).today, 0);
    expect(heart.answer!.today).toMatchObject({ endsAt, activeMs: 7 });
  });

  it('changes what the person just did without asking again', async () => {
    const { api, heart } = setup();
    heart.setUnread(3);
    const notice = (id: string) => ({ id, title: 'T', text: '', from: 'Lee', at: 1 });
    api.heartbeat.mockResolvedValueOnce(heartbeatOf({ notices: [notice('a'), notice('b')], unreadMessages: 2 }));
    await heart.beat();
    heart.dropNotice('a');
    heart.setUnread(0);
    heart.setPresence({ state: 'lunch', note: '', since: 1 });
    expect(heart.answer).toMatchObject({ notices: [notice('b')], unreadMessages: 0, presence: { state: 'lunch' } });
  });

  it('reports the end of the sign-in', async () => {
    const { api, heart, onSignedOut } = setup();
    const gone = new ApiError(401, 'no-access', 'Tracking ended.');
    api.heartbeat.mockRejectedValueOnce(gone);
    await heart.beat();
    expect(onSignedOut).toHaveBeenCalledWith(gone);
  });

  it('throws away an answer for somebody who left meanwhile, and asks once at a time', async () => {
    const { api, heart, onAnswer, onSignedOut } = setup();
    for (const end of ['resolve', 'reject'] as const) {
      const slow = Promise.withResolvers<HeartbeatAnswer>();
      api.heartbeat.mockReturnValueOnce(slow.promise);
      const beat = heart.beat();
      await heart.beat();
      heart.clear();
      if (end === 'resolve') slow.resolve(heartbeatOf());
      else slow.reject(new ApiError(401, 'revoked'));
      await beat;
    }
    expect(api.heartbeat).toHaveBeenCalledTimes(2);
    expect([onAnswer.mock.calls.length, onSignedOut.mock.calls.length, heart.answer]).toEqual([0, 0, null]);
    await heart.beat();
    expect(heart.answer).not.toBeNull();
  });
});
