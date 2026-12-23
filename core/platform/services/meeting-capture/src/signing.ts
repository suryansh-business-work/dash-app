import { createHmac, timingSafeEqual } from 'node:crypto';

/**
 * The signature both sides put on every request: `x-dashapp-timestamp` (seconds) and `x-dashapp-signature`, which is
 * `sha256=<hex>`, the HMAC-SHA256 under the shared secret of `<timestamp>.<METHOD>.<path>.<body>`. The path has no
 * query. The portal's Rust code (`portals/ai/server/src/notetaker/worker.rs`) is the other half of this contract.
 */
export const TIMESTAMP_HEADER = 'x-dashapp-timestamp';
export const SIGNATURE_HEADER = 'x-dashapp-signature';
/** The longest age of a signed request, in seconds. */
export const WINDOW_SECONDS = 300;
/** Shorter secrets are refused on both sides. */
export const MIN_SECRET = 24;

const PREFIX = 'sha256=';

const mac = (secret: string, seconds: number, method: string, path: string, body: string): Buffer =>
  createHmac('sha256', secret).update(`${seconds}.${method}.${path}.${body}`).digest();

/** The signature of a request: `sha256=<hex>`. */
export function sign(secret: string, seconds: number, method: string, path: string, body: string): string {
  return `${PREFIX}${mac(secret, seconds, method, path, body).toString('hex')}`;
}

export interface Signed {
  secret: string;
  seconds: number;
  method: string;
  path: string;
  body: string;
  given: string;
  /** Now, in seconds. */
  now: number;
}

/** Whether `given` is the signature of this request, made no more than {@link WINDOW_SECONDS} from now. */
export function verify(request: Signed): boolean {
  const { secret, seconds, method, path, body, given, now } = request;
  if (Buffer.byteLength(secret) < MIN_SECRET || !Number.isFinite(seconds) || Math.abs(now - seconds) > WINDOW_SECONDS) return false;
  if (!given.startsWith(PREFIX)) return false;
  const hex = given.slice(PREFIX.length);
  if (!/^(?:[0-9a-fA-F]{2})+$/.test(hex)) return false;
  const bytes = Buffer.from(hex, 'hex');
  const expected = mac(secret, seconds, method, path, body);
  return bytes.length === expected.length && timingSafeEqual(bytes, expected);
}
