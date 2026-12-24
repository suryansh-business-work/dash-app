import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { vi } from 'vitest';
import type { Session, ShotFacts } from '../../shared/api.ts';
import type { Permission } from '../../shared/state.ts';
import { LIVE } from '../env.ts';
import type { Fix, Machine, Picture } from '../machine.ts';
import type { Front } from '../record/usage.ts';
import type { Vault, Who } from '../store/account.ts';
import { Tracker } from '../tracker.ts';
import { heartbeatOf, START } from './answers.ts';
import { settle, temp } from './temp.ts';

export const WHO: Who = { person: heartbeatOf().person, org: heartbeatOf().org, portalUrl: LIVE.tracker };
export const WORK = { project: null, task: null, note: '' };
const MINUTE = 60_000;

type Body = Record<string, unknown>;
type Answer = { status?: number; body?: unknown } | 'offline';

/** A server that says yes to everything, until a test changes `answers`. */
class FakeServer {
  heartbeat: Parameters<typeof heartbeatOf>[0] = {};
  answers: Record<string, (body: Body) => Answer> = {};
  calls: { path: string; body: Body }[] = [];

  to = (path: string) => this.calls.filter((call) => call.path === path).map(({ body }) => body);

  sessions = (): Session[] => [...new Map(this.to('sync').flatMap(({ sessions }) => sessions as Session[]).map((session) => [session.id, session])).values()];

  fetch = async (url: string, init: RequestInit): Promise<Response> => {
    const path = url.replace(`${LIVE.tracker}/api/device/`, '').split('?')[0]!;
    const body = (typeof init.body === 'string' ? JSON.parse(init.body) : {}) as Body;
    this.calls.push({ path, body });
    const answer: Answer = this.answers[path]?.(body) ?? { body: this.#usual(path, body) };
    if (answer === 'offline') throw new TypeError('fetch failed');
    return new Response(JSON.stringify(answer.body ?? {}), { status: answer.status ?? 200 });
  };

  #usual(path: string, body: Body): unknown {
    const { today, clockOffsetMs } = heartbeatOf(this.heartbeat);
    const stored = (items: unknown) => (items as { id: string }[]).map(({ id }) => ({ id, status: 'stored' }));
    switch (path) {
      case 'heartbeat': return heartbeatOf(this.heartbeat);
      case 'consent': return { version: 'c1', title: 'Recording', text: 'We record time.', facts: [], accepted: true, acceptedAt: 1 };
      case 'projects': return { version: 'p1', projects: [], defaultProject: null };
      case 'presence': return { presence: { state: body['state'], note: body['note'], since: 1 } };
      case 'sync': return { clockOffsetMs, today, sessions: stored(body['sessions']), intervals: stored(body['intervals']) };
      case 'screenshots': return { id: body['id'], partBytes: 1_000_000, missing: [0], done: false };
      case 'locations': return { items: stored(body['items']) };
      case 'update': return { available: false, required: false, version: null, minimumVersion: null, notes: null, publishedAt: null, file: null, downloadsUrl: 'https://tracker.test/downloads' };
      default: return { id: 'x', partBytes: 1_000_000, missing: [], done: true };
    }
  }
}

export const vaultOf = (available = true): Vault => ({ available: () => available, seal: (secret) => `sealed:${secret}`, open: (sealed) => sealed.replace('sealed:', '') });

/** A person at a computer, a server, and the app between them. Nothing of the real computer is touched. */
export function world({ dir = temp(), now = START, heartbeat = {} as FakeServer['heartbeat'], vault = vaultOf() } = {}) {
  const at = {
    now, mono: 0, idleSince: null as number | null, locked: false, online: true, keys: 0, clicks: 0, front: { name: 'Editor', title: 'Secret plan.txt' } as Front | null,
    pictures: [{ width: 1280, height: 720, bytes: new Uint8Array([1, 2, 3]), thumb: new Uint8Array([4]), webcam: false }] as Picture[], fix: { latitude: 1, longitude: 2, accuracy: 3 } as Fix | null,
    permissions: [] as Permission[],
  };
  const machine = {
    clock: { now: () => at.now, mono: () => at.mono }, facts: () => ({ name: 'DESK', platform: 'win32', osName: 'Windows', osVersion: '11', arch: 'x64' }) as const,
    idleMs: () => (at.idleSince === null ? 0 : at.now - at.idleSince), locked: () => at.locked, online: () => at.online,
    counter: {
      start: vi.fn(), stop: vi.fn(),
      take: () => {
        const { keys, clicks } = at;
        Object.assign(at, { keys: 0, clicks: 0 });
        return { keys, clicks };
      },
    },
    front: vi.fn<Machine['front']>(async () => at.front), pictures: vi.fn<Machine['pictures']>(async () => at.pictures), locate: vi.fn<Machine['locate']>(async () => at.fix),
    permissions: () => at.permissions, openPermission: vi.fn<Machine['openPermission']>(async () => {}), notify: vi.fn<Machine['notify']>(), openUrl: vi.fn<Machine['openUrl']>(async () => {}),
    openInstaller: vi.fn<Machine['openInstaller']>(async () => {}), setOpenAtLogin: vi.fn<Machine['setOpenAtLogin']>(), saveFile: vi.fn<Machine['saveFile']>(async () => true),
  } satisfies Machine;
  const server = new FakeServer();
  server.heartbeat = heartbeat;
  const log = vi.fn();
  const onState = vi.fn();
  const tracker = new Tracker({ dir, version: '1.0.0', platform: 'win32', arch: 'x64', addresses: LIVE, machine, vault, fetch: server.fetch, log, random: () => 0.5, onState });

  /** Time goes by second by second. */
  const pass = async (ms: number) => {
    for (let left = ms; left > 0; left -= 1000) {
      at.now += 1000;
      at.mono += 1000;
      tracker.tick();
      await settle();
    }
  };
  /** The app comes back from a sign-in in the browser. */
  const connect = async () => {
    server.answers['pair'] = () => ({ body: { pairId: 'p', userCode: 'BCDF-2345', verifyUrl: 'https://app.dashapp.cloud/v', portalUrl: 'https://tracker.dashapp.cloud/connect', expiresAt: 0, expiresInSeconds: 600, pollSeconds: 1 } });
    server.answers['token'] = () => ({ body: { status: 'connected', token: 'dtk_secret', device: { id: 'd', name: 'DESK' }, ...WHO } });
    await tracker.signIn.start('');
    await pass(2000);
  };
  const files = () => readdirSync(dir, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name));
  return {
    at, dir, machine, server, log, onState, tracker, pass, files,
    minutes: (count: number) => pass(count * MINUTE),
    connect,
    recording: () => tracker.snapshot().recording,
    told: () => tracker.snapshot().told?.key,
    /** Everything the app wrote to the disk, and everything it sent or logged, as one text. */
    traces: () => [...files().map((file) => readFileSync(file, 'utf8')), JSON.stringify(server.calls), JSON.stringify(log.mock.calls), JSON.stringify(tracker.snapshot())].join('\n'),
    shots: () => server.to('screenshots') as unknown as ShotFacts[],
  };
}

export type World = ReturnType<typeof world>;

/** A world in which somebody is signed in and nothing is recorded yet. */
export async function signedIn(options: Parameters<typeof world>[0] = {}): Promise<World> {
  const made = world(options);
  await made.connect();
  made.server.calls = [];
  return made;
}
