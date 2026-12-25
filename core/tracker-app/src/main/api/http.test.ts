import { describe, expect, it, vi } from 'vitest';
import { deviceApi } from './device.ts';
import { ApiError, failureOf } from './errors.ts';
import { Http, type Fetch } from './http.ts';

const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status });

function setup(answer: (url: string, init: RequestInit) => Response | Promise<Response>) {
  const clock = { now: 1_000_000 };
  const fetch = vi.fn<Fetch>(async (url, init) => answer(url, init));
  const http = new Http({ base: 'https://tracker.test', version: '1.2.3', platform: 'win32', fetch, now: () => clock.now, token: () => token.value });
  const token: { value: string | null } = { value: 'dtk_secret' };
  return { clock, fetch, http, token, api: deviceApi(http) };
}

describe('Http', () => {
  it('sends the headers of the contract, and the token only when there is one', async () => {
    const { http, fetch, token } = setup(() => json({ ok: 1 }));
    await http.post('heartbeat', { a: 1 });
    expect(fetch).toHaveBeenCalledWith('https://tracker.test/api/device/heartbeat', expect.objectContaining({
      method: 'POST', body: '{"a":1}', redirect: 'error', credentials: 'omit',
      headers: {
        accept: 'application/json', 'content-type': 'application/json', 'x-device-api': '1', 'x-tracker-version': '1.2.3', 'x-tracker-platform': 'win32', authorization: 'Bearer dtk_secret',
      },
    }));
    token.value = null;
    await http.get('update');
    expect(fetch.mock.calls[1]![1].headers).not.toHaveProperty('authorization');
  });

  it('tells a final no, a later and a sign-out apart', async () => {
    const answers = [json({ error: 'No.', code: 'consent', fields: { note: 'Short' } }, 403), json({ error: 'Gone', code: 'revoked' }, 401), new Response('<html>', { status: 502 }), new Response('no', { status: 404 })];
    const { http } = setup(() => answers.shift()!);
    const errors = [];
    for (let n = 0; n < 4; n += 1) errors.push(await http.get('x').catch((error: unknown) => error as ApiError));
    expect(errors).toMatchObject([
      { status: 403, code: 'consent', message: 'No.', fields: { note: 'Short' }, passing: false, signedOut: false }, { status: 401, code: 'revoked', passing: false, signedOut: true },
      { status: 502, code: 'server-error', passing: true }, { status: 404, code: 'http-404', message: '', fields: {}, passing: false },
    ]);
  });

  it('treats no network and the page of a hotel the same', async () => {
    const answers = [() => Promise.reject(new TypeError('fetch failed')), () => new Response('<html>Welcome</html>'), () => json('text')];
    const { http } = setup(() => answers.shift()!());
    for (let n = 0; n < 3; n += 1) await expect(http.get('x')).rejects.toMatchObject({ status: 0, code: 'offline', passing: true });
  });

  it('takes only pictures for pictures', async () => {
    const image = (type?: string) => new Response(new Uint8Array([1, 2]), { headers: type ? { 'content-type': type } : {} });
    const answers = [image('image/jpeg'), image('image/svg+xml'), image(), json({ error: 'Switched off.', code: 'off' }, 403)];
    const { http } = setup(() => answers.shift()!);
    expect(await http.getBytes('x')).toEqual({ type: 'image/jpeg', bytes: Buffer.from([1, 2]) });
    for (const code of ['offline', 'offline', 'off']) await expect(http.getBytes('x')).rejects.toMatchObject({ code });
  });

  it('is quiet after a 429, for twice as long each time and at most 15 minutes', async () => {
    let busy = true;
    const { http, clock, fetch } = setup(() => (busy ? new Response('slow down', { status: 429 }) : json({})));
    for (const minutes of [1, 2, 4, 8, 15, 15]) {
      const before = fetch.mock.calls.length;
      await expect(http.get('x')).rejects.toMatchObject({ code: 'slow-down', passing: true });
      clock.now += minutes * 60_000 - 1;
      await expect(http.get('x')).rejects.toMatchObject({ status: 429 });
      expect(fetch.mock.calls.length).toBe(before + 1);
      clock.now += 1;
    }
    busy = false;
    await http.get('x');
    busy = true;
    await expect(http.get('x')).rejects.toThrow(ApiError);
    clock.now += 60_000;
    busy = false;
    await expect(http.get('x')).resolves.toEqual({});
  });
});

describe('the calls of the device API', () => {
  it('go to the paths of the contract', async () => {
    const { api, fetch } = setup(() => json({}));
    const device = { name: 'DESK', platform: 'win32', appVersion: '1', machineId: 'm', osName: 'W', osVersion: '1', arch: 'x64' } as const;
    await api.pair('challenge', 'acme', device);
    await api.pair('challenge', '', device);
    await api.token('p', 'v');
    await api.heartbeat({ clientNow: 1, state: 'stopped', waiting: { intervals: 0, screenshots: 0 } });
    await api.consent();
    await api.answerConsent('c1', 'accept', '');
    await api.sync(1, [], []);
    await api.shot(1, { id: 's', session: 'a', takenAt: 1, screen: 1, width: 1, height: 1, size: 1, sha256: 'x', blurred: false, webcam: false });
    await api.shotPart('s', 2, new Uint8Array([1, 2]));
    await api.deleteShot('s');
    await api.picture('s', true).catch(() => {});
    await api.picture('s', false).catch(() => {});
    await api.attendance();
    await api.markAttendance({ status: 'remote', note: '' });
    await api.keptPlaces('2026-09-21');
    await api.notices(null);
    await api.notices(5);
    await api.projects();
    await api.days('2026-09-01', '2026-09-30');
    await api.day('2026-09-21');
    await api.earnings();
    await api.timeZone('UTC');
    await api.claims();
    await api.addClaim({ id: 'c', day: '2026-09-21', from: '', minutes: 5, reason: 'meeting', project: null, task: null, note: 'abc' });
    await api.withdrawClaim('c');
    await api.presence('lunch', '');
    await api.places(1, []);
    await api.messages();
    await api.sendMessage('m', 'Hello');
    await api.readMessages(5);
    await api.noticeSeen('a/b');
    await api.update('win32', 'x64', '1.0.0');
    await api.signOut();
    expect(fetch.mock.calls.map(([url, { method }]) => `${method} ${url.replace('https://tracker.test/api/device/', '')}`)).toEqual([
      'POST pair', 'POST pair', 'POST token', 'POST heartbeat', 'GET consent', 'POST consent', 'POST sync', 'POST screenshots', 'POST screenshots/s/parts/2', 'POST screenshots/s/delete',
      'GET screenshots/s?size=thumb', 'GET screenshots/s', 'GET attendance', 'POST attendance', 'GET locations?day=2026-09-21', 'GET notices', 'GET notices?before=5',
      'GET projects', 'GET days?from=2026-09-01&to=2026-09-30', 'GET day?day=2026-09-21', 'GET earnings', 'POST time-zone', 'GET claims', 'POST claims', 'POST claims/c/withdraw', 'POST presence', 'POST locations',
      'GET messages', 'POST messages', 'POST messages/read', 'POST notices/a%2Fb/seen', 'GET update?platform=win32&arch=x64&version=1.0.0', 'POST sign-out',
    ]);
    const body = (n: number) => JSON.parse(String(fetch.mock.calls[n]![1].body)) as Record<string, unknown>;
    expect(body(0)).toEqual({ codeChallenge: 'challenge', codeChallengeMethod: 'S256', login: 'acme', device });
    expect(body(1)).not.toHaveProperty('login');
    expect(fetch.mock.calls[8]![1]).toMatchObject({ body: Buffer.from([1, 2]), headers: { 'content-type': 'application/octet-stream' } });
  });
});

describe('failureOf', () => {
  it('gives a sentence for every failure, and the fields of a form', () => {
    expect(failureOf(new Error('secret details'))).toEqual({ code: 'unknown', message: 'That did not work. Try again.', fields: {} });
    expect(failureOf(new ApiError(0, 'offline')).message).toContain('no connection');
    expect(failureOf(new ApiError(422, 'invalid', 'Check the note.', { note: 'Too short' }))).toEqual({ code: 'invalid', message: 'Check the note.', fields: { note: 'Too short' } });
    expect(failureOf(new ApiError(418, 'new-code')).message).toBe('That did not work. Try again.');
  });
});
