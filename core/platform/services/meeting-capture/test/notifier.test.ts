import http from 'node:http';
import { describe, expect, it, vi } from 'vitest';
import { Notifier, type CallbackEvent } from '../src/callback/notifier.js';
import { SIGNATURE_HEADER, TIMESTAMP_HEADER, sign, verify } from '../src/signing.js';
import { listen } from './helpers/serve.js';
import { SECRET } from './helpers/world.js';
import { entries, operations } from './helpers/quiet.js';

const URL_ = 'https://ai.example.com/api/notetaker/worker/acme/events';
const PATH = '/api/notetaker/worker/acme/events';
const event = (over: Record<string, unknown> = {}): CallbackEvent => ({ event: 'status', session: 'm1-1', state: 'LEFT', ...over });
const answer = (status: number, body: unknown = { ok: true, ignored: false }): Response => new Response(JSON.stringify(body), { status });

interface Rig {
  notifier: Notifier;
  send: ReturnType<typeof vi.fn>;
  sleeps: number[];
  clock: { t: number };
}

function rig(replies: (Response | Error)[] | ((n: number) => Response | Error), over: { attempts?: number; giveUpMs?: number } = {}): Rig {
  const clock = { t: 1_700_000_000_000 };
  const sleeps: number[] = [];
  let n = 0;
  const send = vi.fn(async () => {
    const reply = typeof replies === 'function' ? replies(n) : (replies[Math.min(n, replies.length - 1)] as Response | Error);
    n += 1;
    if (reply instanceof Error) throw reply;
    return reply.clone();
  });
  const notifier = new Notifier({
    secret: SECRET,
    attempts: over.attempts ?? 4,
    giveUpMs: over.giveUpMs ?? 3_600_000,
    send: send as unknown as typeof fetch,
    now: () => clock.t,
    sleep: async (ms) => {
      sleeps.push(ms);
      clock.t += ms;
    },
  });
  return { notifier, send, sleeps, clock };
}

const requestOf = (r: Rig, call = 0): { url: string; init: RequestInit & { headers: Record<string, string> } } => {
  const [url, init] = r.send.mock.calls[call] as unknown as [string, RequestInit & { headers: Record<string, string> }];
  return { url, init };
};

describe('the signed callback', () => {
  it('posts the event as JSON with the signature of the exact body, over the path of the callback', async () => {
    const r = rig([answer(200)]);
    await r.notifier.channel(URL_).send(event());
    const { url, init } = requestOf(r);
    expect(url).toBe(URL_);
    expect(init.method).toBe('POST');
    expect(init.redirect).toBe('manual');
    expect(init.body).toBe('{"event":"status","session":"m1-1","state":"LEFT"}');
    expect(init.headers['content-type']).toBe('application/json');
    expect(init.headers[TIMESTAMP_HEADER]).toBe('1700000000');
    // `printf '1700000000.POST./api/notetaker/worker/acme/events.%s' "$body" | openssl dgst -sha256 -hmac <secret>`
    expect(init.headers[SIGNATURE_HEADER]).toBe('sha256=d7f3be14dc8683df529db4471f72eab3848ba9abc5511bc13cd7bfde0311cbc4');
  });

  it('is what the portal accepts: a real server checks it the way the portal does', async () => {
    const seen: { ok: boolean; path: string; body: string }[] = [];
    const server = http.createServer((req, res) => {
      const chunks: Buffer[] = [];
      req.on('data', (c: Buffer) => chunks.push(c));
      req.on('end', () => {
        const body = Buffer.concat(chunks).toString('utf8');
        const ok = verify({
          secret: SECRET,
          seconds: Number(req.headers[TIMESTAMP_HEADER]),
          method: 'POST',
          path: PATH,
          body,
          given: String(req.headers[SIGNATURE_HEADER]),
          now: Math.floor(Date.now() / 1000),
        });
        seen.push({ ok, path: req.url ?? '', body });
        res.writeHead(ok ? 200 : 401, { 'content-type': 'application/json' }).end(JSON.stringify({ ok, ignored: false }));
      });
    });
    const base = await listen(server);
    const channel = new Notifier({ secret: SECRET, attempts: 1, giveUpMs: 1000 }).channel(`${base}${PATH}`);
    await channel.send(event({ text: 'héllo "quoted" ✓' }));
    await channel.send({ event: 'segment', session: 'm1-1', index: 0, startMs: 0, seconds: 2, audioKept: false, lines: [{ startMs: 1, endMs: 2, speaker: '', text: 'x' }] });
    expect(seen.map((s) => [s.ok, s.path])).toEqual([[true, PATH], [true, PATH]]);
    expect(seen[0]?.body).toContain('héllo');
  });

  it('sends the events of a session one after the other, in the order they were given', async () => {
    const order: string[] = [];
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    const r = rig([answer(200)]);
    r.send.mockImplementation(async (_url: string, init: RequestInit) => {
      const state = (JSON.parse(String(init.body)) as { state: string }).state;
      order.push(`start ${state}`);
      if (state === 'A') await held;
      order.push(`end ${state}`);
      return answer(200);
    });
    const channel = r.notifier.channel(URL_);
    void channel.send(event({ state: 'A' }));
    void channel.send(event({ state: 'B' }));
    await new Promise((resolve) => setImmediate(resolve));
    expect(order).toEqual(['start A']);
    release();
    await channel.settled();
    expect(order).toEqual(['start A', 'end A', 'start B', 'end B']);
  });
});

describe('a portal that does not answer', () => {
  it('is asked again with growing pauses, with a fresh signature each time, until it takes the event', async () => {
    const r = rig([answer(503), new Error('connect ECONNREFUSED'), answer(502), answer(200)]);
    const channel = r.notifier.channel(URL_);
    await channel.send(event());
    expect(r.send).toHaveBeenCalledTimes(4);
    expect(r.sleeps).toEqual([1000, 2000, 4000]);
    const stamps = [0, 1, 2, 3].map((n) => requestOf(r, n).init.headers[TIMESTAMP_HEADER]);
    expect(stamps).toEqual(['1700000000', '1700000001', '1700000003', '1700000007']);
    const body = '{"event":"status","session":"m1-1","state":"LEFT"}';
    expect(requestOf(r, 3).init.headers[SIGNATURE_HEADER]).toBe(sign(SECRET, 1_700_000_007, 'POST', PATH, body));
    expect(channel.undelivered).toBe(0);
    expect(operations()).toEqual(['callback.unreachable']);
    expect(JSON.stringify(entries())).not.toContain('ECONNREFUSED');
  });

  it.each([408, 425, 429, 500, 504])('treats %s as a reason to try again', async (status) => {
    const r = rig([answer(status), answer(200)]);
    await r.notifier.channel(URL_).send(event());
    expect(r.send).toHaveBeenCalledTimes(2);
  });

  it.each([400, 401, 403, 404, 413, 302])('does not ask again when the portal refuses with %s', async (status) => {
    const r = rig([answer(status)]);
    const channel = r.notifier.channel(URL_);
    await channel.send(event());
    expect(r.send).toHaveBeenCalledTimes(1);
    expect(channel.undelivered).toBe(0);
    expect(entries()[0]).toMatchObject({ operation: 'callback.refused', status });
  });

  it('puts an event away after its last try, tries again later, and says what it drops', async () => {
    const r = rig((n) => (n < 3 ? answer(503) : answer(200)), { attempts: 3, giveUpMs: 10 * 60_000 });
    const channel = r.notifier.channel(URL_);
    await channel.send(event());
    expect(channel.undelivered).toBe(1);
    expect(operations()).toContain('callback.put_away');

    r.clock.t += 60_000;
    await channel.retryLater();
    expect(r.send).toHaveBeenCalledTimes(4);
    expect(channel.undelivered).toBe(0);
  });

  it('keeps an event that still does not go through, and drops it once it is too old', async () => {
    const r = rig([answer(503)], { attempts: 2, giveUpMs: 10 * 60_000 });
    const channel = r.notifier.channel(URL_);
    await channel.send(event());
    await channel.send(event({ state: 'B' }));
    expect(channel.undelivered).toBe(2);
    await channel.retryLater();
    expect(channel.undelivered).toBe(2);
    r.clock.t += 10 * 60_000 + 1;
    await channel.retryLater();
    expect(channel.undelivered).toBe(0);
    expect(operations().filter((o) => o === 'callback.dropped')).toHaveLength(2);
    await channel.retryLater();
  });

  it('says so when the portal answers that it ignored the event, and goes on', async () => {
    const r = rig([answer(200, { ok: true, ignored: true }), new Response('not json', { status: 200 })]);
    const channel = r.notifier.channel(URL_);
    await channel.send(event());
    await channel.send(event());
    expect(operations()).toEqual(['callback.ignored']);
    expect(channel.undelivered).toBe(0);
  });
});
