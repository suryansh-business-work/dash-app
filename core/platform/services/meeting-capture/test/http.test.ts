import { access, readdir } from 'node:fs/promises';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createApp } from '../src/http/app.js';
import { routesOf } from '../src/http/routes.js';
import type { SessionManager } from '../src/sessions/manager.js';
import { SIGNATURE_HEADER, TIMESTAMP_HEADER, sign } from '../src/signing.js';
import { listen } from './helpers/serve.js';
import { SECRET, SPEC, managerOf, part, snap, waitFor, world, type World } from './helpers/world.js';

const NOW = 1_700_000_000;
const RULES = { callbackHosts: [] as string[], maxAudioRetentionHours: 720 };

interface Answer {
  status: number;
  body: Record<string, unknown>;
}

interface Client {
  w: World;
  manager: SessionManager;
  /** A request signed with the shared secret. */
  call: (method: string, path: string, body?: unknown, headers?: Record<string, string>) => Promise<Answer>;
  /** A request exactly as the caller gives it (headers, body). */
  raw: (method: string, path: string, init?: { headers?: Record<string, string>; body?: string }) => Promise<Answer>;
}

async function setup(maxSessions = 1, rules = RULES): Promise<Client> {
  const w = await world();
  w.hold = true;
  w.page.look = () => snap('in');
  const manager = managerOf(w, { maxSessions });
  const base = await listen(createApp(routesOf(manager, rules), { secret: SECRET, now: () => NOW }));
  const raw: Client['raw'] = async (method, at, init = {}) => {
    const answer = await fetch(`${base}${at}`, { method, ...init });
    return { status: answer.status, body: (await answer.json()) as Record<string, unknown> };
  };
  const call: Client['call'] = (method, at, body, headers = {}) => {
    const text = body === undefined ? '' : JSON.stringify(body);
    const signed = {
      [TIMESTAMP_HEADER]: String(NOW),
      [SIGNATURE_HEADER]: sign(SECRET, NOW, method, at.split('?')[0] ?? at, text),
    };
    return raw(method, at, { headers: { ...signed, ...headers, ...(text ? { 'content-type': 'application/json' } : {}) }, body: text || undefined });
  };
  return { w, manager, call, raw };
}

/** What the portal sends, as its Rust code builds it (keys in alphabetical order, no spaces). */
const start = (over: Record<string, unknown> = {}): Record<string, unknown> => ({
  aloneMinutes: 5,
  audioRetentionHours: 0,
  callback: SPEC.callback,
  consentMessage: 'Hello',
  displayName: 'Note Taker',
  id: 'm1-1',
  language: 'mixed',
  maxMinutes: 120,
  meetingUrl: SPEC.meetingUrl,
  org: 'acme',
  segmentSeconds: 300,
  ...over,
});

const refused = (answer: Answer): unknown => (answer.body.error as { code: string }).code;

describe('GET /health', () => {
  it('answers without a signature and says how busy the worker is', async () => {
    const { raw, call } = await setup(2);
    expect(await raw('GET', '/health')).toEqual({ status: 200, body: { ok: true, active: 0, max: 2 } });
    await call('POST', '/sessions', start());
    expect((await raw('GET', '/health')).body).toMatchObject({ active: 1 });
  });
});

describe('who may ask', () => {
  it('refuses a request without a signature, with a wrong one, an old one, or for another body, before anything else', async () => {
    const { raw, call } = await setup();
    const headers = (over: Record<string, string> = {}): Record<string, string> => ({
      [TIMESTAMP_HEADER]: String(NOW),
      [SIGNATURE_HEADER]: sign(SECRET, NOW, 'POST', '/sessions', '{}'),
      ...over,
    });
    const answers = await Promise.all([
      raw('POST', '/sessions', { body: '{}' }),
      raw('POST', '/sessions', { body: '{}', headers: headers({ [SIGNATURE_HEADER]: 'sha256=00' }) }),
      raw('POST', '/sessions', { body: '{}', headers: headers({ [SIGNATURE_HEADER]: sign('another-secret-of-24-chars!!', NOW, 'POST', '/sessions', '{}') }) }),
      raw('POST', '/sessions', { body: '{}', headers: headers({ [TIMESTAMP_HEADER]: String(NOW - 301), [SIGNATURE_HEADER]: sign(SECRET, NOW - 301, 'POST', '/sessions', '{}') }) }),
      raw('POST', '/sessions', { body: '{}', headers: headers({ [TIMESTAMP_HEADER]: 'yesterday' }) }),
      raw('POST', '/sessions', { body: '{"id":"changed"}', headers: headers() }),
      raw('GET', '/sessions/m1-1', { headers: headers() }),
      raw('GET', '/nothing-here'),
      raw('DELETE', '/sessions/m1-1'),
    ]);
    for (const answer of answers) expect(answer).toEqual({ status: 401, body: { error: { code: 'UNAUTHORIZED', message: 'This request is not signed.' } } });
    expect((await call('GET', '/sessions/m1-1')).status).toBe(404);
  });

  it('knows the request the portal signs: a replay of the exact bytes of its start request', async () => {
    const { raw, w } = await setup();
    const body =
      '{"aloneMinutes":5,"audioRetentionHours":0,"callback":"https://ai.example.com/api/notetaker/worker/acme/events","consentMessage":"Hello","displayName":"Note Taker","id":"m1-1","language":"mixed","maxMinutes":120,"meetingUrl":"https://meet.google.com/abc-defg-hij","org":"acme","segmentSeconds":300}';
    // `printf '1700000000.POST./sessions.%s' "$body" | openssl dgst -sha256 -hmac a-test-secret-of-at-least-24-chars`
    const signature = 'sha256=d99b1dddf7373053860c9d569e412f37235ceb1769715403237947257b268a04';
    expect(signature).toBe(sign(SECRET, NOW, 'POST', '/sessions', body));
    const answer = await raw('POST', '/sessions', { body, headers: { [TIMESTAMP_HEADER]: String(NOW), [SIGNATURE_HEADER]: signature, 'content-type': 'application/json' } });
    expect(answer.status).toBe(201);
    expect(answer.body).toMatchObject({ segmentsTotal: 0, recordedSeconds: 0, reasonCode: null });
    expect(w.callbacks).toEqual([SPEC.callback]);
  });

  it('signs the path without its query, and answers an unknown route 404 only to a signed request', async () => {
    const { call } = await setup();
    expect((await call('GET', '/sessions/none?x=1')).status).toBe(404);
    const answer = await call('GET', '/nothing');
    expect(answer).toEqual({ status: 404, body: { error: { code: 'NO_ROUTE', message: 'There is nothing here' } } });
  });
});

describe('POST /sessions', () => {
  it('starts a session and answers where it stands', async () => {
    const { call, manager } = await setup();
    const answer = await call('POST', '/sessions', start());
    expect(answer.status).toBe(201);
    expect(answer.body).toMatchObject({ state: 'LAUNCHING', reasonCode: null, reason: null, admittedAt: null, endedAt: null, recordedSeconds: 0, segmentsTotal: 0 });
    expect(typeof answer.body.startedAt).toBe('string');
    expect(manager.active).toBe(1);
  });

  it('answers the same session to the same request, and says DUPLICATE to another one with the same id', async () => {
    const { call, manager } = await setup(2);
    await call('POST', '/sessions', start());
    const again = await call('POST', '/sessions', start());
    expect(again.status).toBe(200);
    expect(manager.count).toBe(1);
    const other = await call('POST', '/sessions', start({ meetingUrl: 'https://meet.google.com/zzz-yyyy-xxx' }));
    expect([other.status, refused(other)]).toEqual([409, 'DUPLICATE']);
    const elsewhere = await call('POST', '/sessions', start({ org: 'other' }));
    expect([elsewhere.status, refused(elsewhere)]).toEqual([409, 'DUPLICATE']);
  });

  it('says AT_CAPACITY when every slot is used (and takes a new one once a session is over)', async () => {
    const { call, w } = await setup(1);
    await call('POST', '/sessions', start());
    const full = await call('POST', '/sessions', start({ id: 'm2-1' }));
    expect(full.status).toBe(429);
    expect(full.body).toEqual({ error: { code: 'AT_CAPACITY', message: 'Every note taker slot on this worker is in use' } });
    await call('POST', '/sessions/m1-1/leave');
    const room = await call('POST', '/sessions', start({ id: 'm2-1' }));
    expect(room.status).toBe(201);
    expect(w.callbacks).toHaveLength(2);
  });

  it('says DISK_FULL when there is not enough free disk, and starts nothing', async () => {
    const { call, w, manager } = await setup();
    w.free = 0;
    const answer = await call('POST', '/sessions', start());
    expect(answer.status).toBe(507);
    expect(answer.body).toEqual({ error: { code: 'DISK_FULL', message: 'The worker does not have enough free disk to record' } });
    expect(manager.count).toBe(0);
    expect(w.launches).toBe(0);
  });

  it('says what is wrong with a request, never what it said', async () => {
    const { call, raw } = await setup();
    const bad = await call('POST', '/sessions', start({ meetingUrl: 'https://evil.example.com/abc-defg-hij', maxMinutes: 3, id: '../x', displayName: '' }));
    expect(bad.status).toBe(400);
    const fields = (bad.body.error as { fields: { path: string }[] }).fields.map((f) => f.path);
    expect(fields).toEqual(['id', 'meetingUrl', 'displayName', 'maxMinutes']);
    expect(JSON.stringify(bad.body)).not.toContain('evil.example.com');
    const notJson = await raw('POST', '/sessions', { body: 'nope', headers: { [TIMESTAMP_HEADER]: String(NOW), [SIGNATURE_HEADER]: sign(SECRET, NOW, 'POST', '/sessions', 'nope') } });
    expect([notJson.status, refused(notJson)]).toEqual([400, 'INVALID_JSON']);
    const huge = 'x'.repeat(70_000);
    const big = await raw('POST', '/sessions', { body: huge, headers: { [TIMESTAMP_HEADER]: String(NOW), [SIGNATURE_HEADER]: sign(SECRET, NOW, 'POST', '/sessions', huge) } });
    expect([big.status, refused(big)]).toEqual([413, 'BODY_TOO_LARGE']);
  });

  it('refuses a callback to a host it was not told it may post to', async () => {
    const { call, manager } = await setup(1, { ...RULES, callbackHosts: ['ai.example.com'] });
    const answer = await call('POST', '/sessions', start({ callback: 'https://evil.example.com/hook' }));
    expect(answer.status).toBe(400);
    expect(manager.count).toBe(0);
    expect((await call('POST', '/sessions', start())).status).toBe(201);
  });
});

describe('the routes of a session', () => {
  it('GET /sessions/{id} answers the view, and 404 for a session it does not know', async () => {
    const { call } = await setup();
    await call('POST', '/sessions', start());
    expect((await call('GET', '/sessions/m1-1')).body).toMatchObject({ segmentsTotal: 0 });
    expect(await call('GET', '/sessions/zzz-1')).toEqual({ status: 404, body: { error: { code: 'NOT_FOUND', message: 'Session not found' } } });
  });

  it('POST /sessions/{id}/leave leaves and answers the final view', async () => {
    const { call } = await setup();
    await call('POST', '/sessions', start());
    const left = await call('POST', '/sessions/m1-1/leave', {});
    expect(left.status).toBe(200);
    expect(left.body).toMatchObject({ state: 'LEFT', reasonCode: 'LEAVE_REQUESTED' });
    expect((await call('POST', '/sessions/m1-1/leave', {})).body).toMatchObject({ state: 'LEFT' });
    expect((await call('POST', '/sessions/none-1/leave', {})).status).toBe(404);
  });

  it('DELETE /sessions/{id}/segments/{index} deletes the audio of a part, once or twice', async () => {
    const { call, w } = await setup();
    await call('POST', '/sessions', start({ audioRetentionHours: 2 }));
    const dir = path.join(w.dir, 'sessions', 'm1-1');
    await part(dir, 0, 2);
    await part(dir, 1, 1.5);
    // The recording is not over: the newest part is still being written.
    expect(await call('DELETE', '/sessions/m1-1/segments/1')).toMatchObject({ status: 409, body: { error: { code: 'NOT_READY' } } });
    await call('POST', '/sessions/m1-1/leave', {});
    await waitFor(() => w.channel.sent.filter((e) => e.event === 'segment').length === 2);
    expect(await readdir(dir)).toEqual(['seg0000.wav', 'seg0001.wav']);
    expect(await call('DELETE', '/sessions/m1-1/segments/0')).toEqual({ status: 200, body: { deleted: true } });
    expect(await readdir(dir)).toEqual(['seg0001.wav']);
    expect((await call('DELETE', '/sessions/m1-1/segments/0')).status).toBe(200);
    expect(await call('DELETE', '/sessions/m1-1/segments/9')).toMatchObject({ status: 404, body: { error: { code: 'NOT_FOUND' } } });
    expect(await call('DELETE', '/sessions/m1-1/segments/x')).toMatchObject({ status: 400, body: { error: { code: 'INVALID_SEGMENT' } } });
    expect((await call('DELETE', '/sessions/none-1/segments/0')).status).toBe(404);
  });

  it('DELETE /sessions/{id} leaves, forgets the session and deletes every file', async () => {
    const { call, w, manager } = await setup();
    await call('POST', '/sessions', start());
    const dir = path.join(w.dir, 'sessions', 'm1-1');
    await part(dir, 0, 2);
    expect(await call('DELETE', '/sessions/m1-1')).toEqual({ status: 200, body: { removed: true } });
    expect(manager.count).toBe(0);
    await expect(access(dir)).rejects.toThrow();
    expect((await call('GET', '/sessions/m1-1')).status).toBe(404);
    expect((await call('DELETE', '/sessions/m1-1')).status).toBe(404);
    // The slot is free again.
    expect((await call('POST', '/sessions', start())).status).toBe(201);
  });
});
