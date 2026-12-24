import { describe, expect, it } from 'vitest';
import { Reply, createApp, jsonOf, type Route } from '../src/http/app.js';
import { SIGNATURE_HEADER, TIMESTAMP_HEADER, sign } from '../src/signing.js';
import { listen } from './helpers/serve.js';
import { SECRET } from './helpers/world.js';
import { operations } from './helpers/quiet.js';

const NOW = 1_700_000_000;
async function serve(routes: Route[]): Promise<(method: string, path: string, body?: string) => Promise<Response>> {
  const base = await listen(createApp(routes, { secret: SECRET, now: () => NOW }));
  return (method, path, body = '') =>
    fetch(`${base}${path}`, {
      method,
      headers: { [TIMESTAMP_HEADER]: String(NOW), [SIGNATURE_HEADER]: sign(SECRET, NOW, method, path, body) },
      body: body || undefined,
    });
}

describe('the small server', () => {
  it('passes the params of the path to the handler, and the body as it was signed', async () => {
    const call = await serve([
      { method: 'POST', path: '/things/:id', handler: ({ params, body }) => ({ id: params.id, body }) },
      { method: 'GET', path: '/made', handler: () => new Reply(201, { made: true }) },
    ]);
    const answer = await call('POST', '/things/a%20b', '{"x":1}');
    expect(await answer.json()).toEqual({ id: 'a b', body: '{"x":1}' });
    expect(answer.headers.get('cache-control')).toBe('no-store');
    const made = await call('GET', '/made');
    expect([made.status, await made.json()]).toEqual([201, { made: true }]);
  });

  it('does not match a path with a broken escape, or another method', async () => {
    const call = await serve([{ method: 'GET', path: '/things/:id', handler: () => ({}) }]);
    expect((await call('GET', '/things/%E0%A4%A')).status).toBe(404);
    expect((await call('POST', '/things/1')).status).toBe(404);
  });

  it('answers 500 without saying what went wrong', async () => {
    const call = await serve([
      {
        method: 'GET',
        path: '/boom',
        handler: () => {
          throw new Error('database password is hunter2');
        },
      },
    ]);
    const answer = await call('GET', '/boom');
    expect([answer.status, await answer.json()]).toEqual([500, { error: { code: 'INTERNAL', message: 'The meeting capture worker failed' } }]);
    expect(JSON.stringify(operations())).not.toContain('hunter2');
    expect(operations()).toContain('http.error');
  });

  it('reads an empty body as an empty object, and refuses text that is not JSON', () => {
    expect(jsonOf('')).toEqual({});
    expect(jsonOf('{"a":1}')).toEqual({ a: 1 });
    expect(() => jsonOf('{')).toThrow('The request is not JSON');
  });
});
