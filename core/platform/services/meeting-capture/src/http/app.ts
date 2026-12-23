import http from 'node:http';
import { WorkerError } from '../errors.js';
import { errorName, log } from '../log.js';
import { SIGNATURE_HEADER, TIMESTAMP_HEADER, verify } from '../signing.js';

/**
 * A very small HTTP server for one client: the portal, over a private network, with the signature of `signing.ts` on
 * every request. There is no CORS, no cookie and no page here, and nothing answers without a good signature but
 * `GET /health`.
 */

export interface AppRequest {
  params: Readonly<Record<string, string>>;
  /** The request body exactly as sent (it is what was signed). */
  body: string;
}

/** A JSON answer with a status other than 200. */
export class Reply {
  readonly status: number;
  readonly body: unknown;

  constructor(status: number, body: unknown) {
    this.status = status;
    this.body = body;
  }
}

export type Handler = (request: AppRequest) => unknown;

export interface Route {
  method: 'GET' | 'POST' | 'DELETE';
  path: string;
  handler: Handler;
  /** Answers without a signature. */
  open?: boolean;
}

export interface AppOptions {
  secret: string;
  /** Now, in seconds. */
  now?: () => number;
}

const MAX_BODY_BYTES = 64 * 1024;

interface Compiled extends Route {
  parts: string[];
}

const split = (path: string): string[] => path.split('/').filter(Boolean);

function match(route: Compiled, method: string, parts: readonly string[]): Record<string, string> | null {
  if (route.method !== method || route.parts.length !== parts.length) return null;
  const params: Record<string, string> = {};
  for (const [index, part] of route.parts.entries()) {
    const given = String(parts[index]);
    if (part.startsWith(':')) {
      try {
        params[part.slice(1)] = decodeURIComponent(given);
      } catch {
        return null;
      }
    } else if (part !== given) {
      return null;
    }
  }
  return params;
}

async function readBody(raw: http.IncomingMessage): Promise<string> {
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of raw as AsyncIterable<Buffer>) {
    size += chunk.length;
    if (size > MAX_BODY_BYTES) throw new WorkerError('BODY_TOO_LARGE', 'The request is too large', 413);
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString('utf8');
}

/** The request's JSON; an empty body is an empty object. */
export function jsonOf(body: string): unknown {
  try {
    return JSON.parse(body || '{}');
  } catch {
    throw new WorkerError('INVALID_JSON', 'The request is not JSON');
  }
}

export function sendJson(res: http.ServerResponse, status: number, body: unknown): void {
  const text = JSON.stringify(body);
  res.writeHead(status, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(text), 'cache-control': 'no-store' });
  res.end(text);
}

function sendError(res: http.ServerResponse, error: unknown): void {
  if (res.headersSent) {
    res.destroy();
    return;
  }
  if (error instanceof WorkerError) {
    const fields = error.fields.length > 0 ? { fields: error.fields } : {};
    sendJson(res, error.status, { error: { code: error.code, message: error.message, ...fields } });
    return;
  }
  log.warn('http.error', { name: errorName(error) });
  sendJson(res, 500, { error: { code: 'INTERNAL', message: 'The meeting capture worker failed' } });
}

const unsigned = (): WorkerError => new WorkerError('UNAUTHORIZED', 'This request is not signed.', 401);

export function createApp(routes: readonly Route[], options: AppOptions): http.Server {
  const compiled: Compiled[] = routes.map((route) => ({ ...route, parts: split(route.path) }));
  const clock = options.now ?? ((): number => Math.floor(Date.now() / 1000));

  const handle = async (raw: http.IncomingMessage, res: http.ServerResponse): Promise<void> => {
    const method = String(raw.method);
    // The path as it was sent, which is what the portal signed: no query, no decoding.
    const path = String(raw.url).split('?')[0] ?? '/';
    const parts = split(path);
    const open = compiled.find((route) => route.open && match(route, method, parts));
    const body = open ? '' : await readBody(raw);
    if (!open) {
      const header = (name: string): string => String(raw.headers[name] ?? '');
      const seconds = Number(header(TIMESTAMP_HEADER));
      const good = verify({ secret: options.secret, seconds, method, path, body, given: header(SIGNATURE_HEADER), now: clock() });
      if (!good) {
        log.warn('http.unsigned', { method, reason: header(SIGNATURE_HEADER) ? 'bad_or_old' : 'missing' });
        throw unsigned();
      }
    }
    for (const route of compiled) {
      const params = match(route, method, parts);
      if (!params) continue;
      const answer = await route.handler({ params, body });
      if (answer instanceof Reply) sendJson(res, answer.status, answer.body);
      else sendJson(res, 200, answer);
      return;
    }
    throw new WorkerError('NO_ROUTE', 'There is nothing here', 404);
  };

  return http.createServer((raw, res) => {
    handle(raw, res).catch((error: unknown) => sendError(res, error));
  });
}
