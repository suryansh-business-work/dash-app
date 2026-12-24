/**
 * Single sign-on for the organization portals (core/platform/README.md "Sign-in"). On sign-in the super-admin sets
 * `dashapp_sso`: an Ed25519 JWT for every *.dashapp.cloud portal, which checks it with the public key only.
 *
 *   PORTAL_SSO_PRIVATE_KEY_FILE  PEM of the Ed25519 private key (deploy.sh makes it); without it no token is issued
 *   PORTAL_SSO_COOKIE_DOMAIN     .dashapp.cloud in production; unset locally (the cookie stays on localhost)
 */
import { createPrivateKey, sign, type KeyObject } from 'node:crypto';
import fs from 'node:fs';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { catalog } from './catalog.ts';

export const SSO_COOKIE = 'dashapp_sso';
export const ISSUER = 'app.dashapp.cloud';
export const AUDIENCE = 'dashapp-portals';
export const SSO_TTL_SECONDS = 12 * 60 * 60;

/** `session`: the id of the sign-in this token belongs to, so a portal can end it (account/sessions.ts). */
export type SsoUser = { id: string; email: string; name: string; admin: boolean; session?: string; /** How the person reads dates and times; the portals use it before the organization's. */ dateFormat?: string; timeFormat?: string };

let key: KeyObject | null | undefined;

function privateKey(): KeyObject | null {
  if (key !== undefined) return key;
  const file = process.env.PORTAL_SSO_PRIVATE_KEY_FILE;
  key = null;
  if (file) {
    try {
      key = createPrivateKey(fs.readFileSync(file));
      if (key.asymmetricKeyType !== 'ed25519') throw new Error('the key is not Ed25519');
    } catch (error) {
      console.error(`SSO is off: cannot use ${file}:`, error instanceof Error ? error.message : error);
      key = null;
    }
  }
  return key;
}

/** For tests: use this key instead of the file. */
export function setSsoKey(k: KeyObject | null): void {
  key = k;
}

const b64 = (value: string | Buffer) => Buffer.from(value).toString('base64url');

export function signToken(user: SsoUser, now = Math.floor(Date.now() / 1000), ttl = SSO_TTL_SECONDS): string | null {
  const k = privateKey();
  if (!k) return null;
  const header = b64(JSON.stringify({ alg: 'EdDSA', typ: 'JWT' }));
  const payload = b64(JSON.stringify({
    iss: ISSUER, aud: AUDIENCE, sub: user.id, email: user.email, name: user.name, adm: user.admin, iat: now, exp: now + ttl,
    ...(user.session ? { sid: user.session } : {}), ...(user.dateFormat ? { dfm: user.dateFormat } : {}), ...(user.timeFormat ? { tfm: user.timeFormat } : {}),
  }));
  const signature = sign(null, Buffer.from(`${header}.${payload}`), k);
  return `${header}.${payload}.${b64(signature)}`;
}

function cookie(value: string, maxAge: number, secure: boolean): string {
  const domain = process.env.PORTAL_SSO_COOKIE_DOMAIN?.trim();
  return `${SSO_COOKIE}=${value}; HttpOnly; SameSite=Lax; Path=/; Max-Age=${maxAge}${domain ? `; Domain=${domain}` : ''}${secure ? '; Secure' : ''}`;
}

export function appendCookie(res: ServerResponse, value: string): void {
  const existing = res.getHeader('set-cookie');
  const list = Array.isArray(existing) ? existing : existing ? [String(existing)] : [];
  res.setHeader('set-cookie', [...list, value]);
}

/** Sets (or refreshes) the portals' sign-in cookie, for `ttl` seconds. Does nothing when SSO is off. */
export function issueSso(res: ServerResponse, user: SsoUser, secure: boolean, ttl = SSO_TTL_SECONDS): void {
  const token = signToken(user, undefined, ttl);
  if (token) appendCookie(res, cookie(token, ttl, secure));
}

export function clearSso(res: ServerResponse, secure: boolean): void {
  appendCookie(res, cookie('', 0, secure));
}

/**
 * Where /sso may send people back: a portal of the platform domain over https, or localhost while the super-admin
 * itself runs locally. Anything else goes to the super-admin's home page.
 */
export function safeReturn(raw: string | null, publicMode: boolean): string | null {
  if (!raw) return null;
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if (url.username || url.password) return null;
  const domain = catalog().domain;
  if (url.protocol === 'https:' && (url.hostname === domain || url.hostname.endsWith(`.${domain}`))) return url.href;
  if (!publicMode && url.protocol === 'http:' && (url.hostname === 'localhost' || url.hostname === '127.0.0.1')) return url.href;
  return null;
}

export function readCookie(req: IncomingMessage, name: string): string | null {
  for (const part of (req.headers.cookie ?? '').split(';')) {
    const [k, ...rest] = part.trim().split('=');
    if (k === name) return rest.join('=') || null;
  }
  return null;
}
