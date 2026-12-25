import { API_VERSION, type Platform } from '../../shared/api.ts';
import { ApiError } from './errors.ts';

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

/** The bytes of a picture, and what kind it is. */
export type Bytes = { type: string; bytes: Buffer };

export type HttpOptions = { base: string; version: string; platform: Platform; fetch: Fetch; now: () => number; token: () => string | null };

const TIMEOUT_MS = 30_000;
const SLOW_FIRST_MS = 60_000;
const SLOW_MAX_MS = 15 * 60_000;

/**
 * Calls of the device API: its headers, JSON both ways, and one kind of error. After a 429 nothing is sent for a minute,
 * then for twice as long each time, up to 15 minutes; calls in that time fail at once.
 */
export class Http {
  #options: HttpOptions;
  #quietUntil = 0;
  #quietMs = 0;

  constructor(options: HttpOptions) {
    this.#options = options;
  }

  get<T>(path: string): Promise<T> {
    return this.#send(path, { method: 'GET' });
  }

  post<T>(path: string, body: object = {}): Promise<T> {
    return this.#send(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
  }

  postBytes<T>(path: string, bytes: Uint8Array): Promise<T> {
    return this.#send(path, { method: 'POST', headers: { 'content-type': 'application/octet-stream' }, body: Buffer.from(bytes) });
  }

  /** A picture. Everything that is not one is no answer. */
  getBytes(path: string): Promise<Bytes> {
    return this.#send(path, { method: 'GET', headers: { accept: 'image/*, application/json' } }, pictureOf);
  }

  async #send<T>(path: string, init: RequestInit, read: (response: Response) => Promise<object | null> = bodyOf): Promise<T> {
    const { base, version, platform, now, token, fetch } = this.#options;
    if (now() < this.#quietUntil) throw new ApiError(429, 'slow-down');
    const key = token();
    const headers = {
      accept: 'application/json', ...init.headers, 'x-device-api': API_VERSION, 'x-tracker-version': version, 'x-tracker-platform': platform,
      ...(key && { authorization: `Bearer ${key}` }),
    };
    let response: Response;
    try {
      response = await fetch(`${base}/api/device/${path}`, { ...init, headers, redirect: 'error', credentials: 'omit', cache: 'no-store', signal: AbortSignal.timeout(TIMEOUT_MS) });
    } catch {
      throw new ApiError(0, 'offline');
    }
    const answer = await (response.ok ? read : bodyOf)(response);
    if (response.status === 429) {
      this.#quietMs = Math.min(Math.max(this.#quietMs * 2, SLOW_FIRST_MS), SLOW_MAX_MS);
      this.#quietUntil = now() + this.#quietMs;
      throw new ApiError(429, 'slow-down');
    }
    this.#quietMs = 0;
    if (response.ok && answer) return answer as T;
    throw errorFrom(response.status, answer as Record<string, unknown> | null);
  }
}

async function pictureOf(response: Response): Promise<Bytes | null> {
  const type = response.headers.get('content-type') ?? '';
  if (!/^image\/(jpeg|png|webp)$/.test(type)) return null;
  return { type, bytes: Buffer.from(await response.arrayBuffer()) };
}

async function bodyOf(response: Response): Promise<Record<string, unknown> | null> {
  try {
    const value: unknown = await response.json();
    return typeof value === 'object' ? (value as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/** A success without JSON comes from something in between (a hotel's login page): the same as no connection. */
function errorFrom(status: number, body: Record<string, unknown> | null): ApiError {
  if (status < 400) return new ApiError(0, 'offline');
  if (status >= 500) return new ApiError(status, 'server-error');
  const { code, error, fields } = body ?? {};
  return new ApiError(status, typeof code === 'string' ? code : `http-${status}`, typeof error === 'string' ? error : '', fields && typeof fields === 'object' ? (fields as Record<string, string>) : {});
}
