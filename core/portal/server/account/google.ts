/**
 * Continue with Google, for people who have an account here already. Google says which address is theirs; the account
 * with that address is signed in to, with its second step when it has one. Nobody new is made and nothing is linked.
 *
 * Off until PORTAL_GOOGLE_CLIENT_ID and PORTAL_GOOGLE_CLIENT_SECRET are set. What belongs together (state, nonce, the
 * PKCE verifier) is sealed in a cookie of the browser that started, so an answer meant for another browser is refused.
 *
 *   GET  /api/auth/google            to Google
 *   GET  /api/auth/google/callback   back from Google: finds the account, then to the sign-in page
 *   POST /api/auth/google/finish     that page asks for the session, as it does after a password
 *
 * The last step is a request of our own page because the callback comes from another site: the browser does not send
 * our strict cookies with it, such as the one that knows this device.
 */
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { z } from 'zod';
import { clientIp, sha256, users, type PublicUser } from '../auth.ts';
import { fetchService } from '../clients/http.ts';
import { PORT } from '../config.ts';
import { appendCookie, readCookie } from '../platform/sso.ts';
import { cookieSecurity, PUBLIC_MODE } from '../publicMode.ts';
import { requestLimit } from '../rateLimit.ts';
import { decryptSecret, encryptSecret } from '../secrets.ts';
import { HttpError } from '../validate.ts';
import { close, expired, find, open } from './codes.ts';
import { passed, type SecondStep } from './signIn.ts';

const COOKIE = 'portal_google';
const MINUTES = 10;
/** Google's addresses; tests put a server of their own in their place. */
const AUTH_URL = process.env.PORTAL_GOOGLE_AUTH_URL ?? 'https://accounts.google.com/o/oauth2/v2/auth';
const TOKEN_URL = process.env.PORTAL_GOOGLE_TOKEN_URL ?? 'https://oauth2.googleapis.com/token';
const ISSUERS = ['https://accounts.google.com', 'accounts.google.com'];
const limit = requestLimit(30, 15 * 60_000, 'Too many attempts. Try again in a few minutes.');

const client = () => {
  const { PORTAL_GOOGLE_CLIENT_ID: id, PORTAL_GOOGLE_CLIENT_SECRET: secret } = process.env;
  return id && secret ? { id, secret } : null;
};
/** `GET /api/auth/ways`: what the sign-in page can offer besides a password. */
export type Ways = { google: boolean; company: boolean };
export const googleReady = (): boolean => client() !== null;
const redirectUri = (): string => `${PUBLIC_MODE.origin ?? `http://localhost:${PORT}`}/api/auth/google/callback`;

/** Where the person came from: the organization's login page, and what they wanted to open. */
type Back = { page: string; next: string };
type Started = Back & { kind: 'started'; state: string; nonce: string; verifier: string; until: number };
type Found = { kind: 'found'; challenge: string; until: number };

function seal(res: ServerResponse, value: Started | Found | null): void {
  const content = value ? encryptSecret(JSON.stringify(value)) : '';
  // The first one has to come back with the redirect from Google; the second is only for our own page.
  const site = value?.kind === 'started' ? 'Lax' : 'Strict';
  appendCookie(res, `${COOKIE}=${content}; HttpOnly; SameSite=${site}; Path=/api/auth/google; Max-Age=${value ? MINUTES * 60 : 0}${cookieSecurity(PUBLIC_MODE)}`);
}

function unseal<K extends 'started' | 'found'>(req: IncomingMessage, kind: K): Extract<Started | Found, { kind: K }> | null {
  try {
    const value = JSON.parse(decryptSecret(readCookie(req, COOKIE) ?? '')) as Started | Found;
    return value.kind === kind && value.until > Date.now() ? (value as Extract<Started | Found, { kind: K }>) : null;
  } catch {
    return null;
  }
}

function redirect(res: ServerResponse, location: string): void {
  res.writeHead(302, { location, 'cache-control': 'no-store', 'referrer-policy': 'no-referrer' });
  res.end();
}

/** To the sign-in page they came from, which says what happened (`google`). `next` is checked by that page, as always. */
function toPage(res: ServerResponse, { page, next }: Back, google: 'done' | 'cancelled' | 'failed' | 'unknown' | 'unproven'): void {
  redirect(res, `${page ? `/login/${page}` : '/signin'}?google=${google}${next ? `&next=${encodeURIComponent(next)}` : ''}`);
}

const s256 = (value: string) => createHash('sha256').update(value).digest('base64url');
const same = (a: string, b: string) => a.length === b.length && timingSafeEqual(Buffer.from(a), Buffer.from(b));

/** `GET /api/auth/google?next=&page=` */
export function startGoogle(req: IncomingMessage, res: ServerResponse, url: URL): void {
  const google = client();
  if (!google) throw new HttpError(404, 'Not found');
  limit(clientIp(req));
  const page = /^[a-z0-9-]{3,40}$/.exec(url.searchParams.get('page') ?? '')?.[0] ?? '';
  const next = (url.searchParams.get('next') ?? '').slice(0, 1000);
  const random = () => randomBytes(32).toString('base64url');
  const started: Started = { kind: 'started', page, next, state: random(), nonce: random(), verifier: random(), until: Date.now() + MINUTES * 60_000 };
  seal(res, started);
  const ask = new URL(AUTH_URL);
  ask.search = new URLSearchParams({
    client_id: google.id, redirect_uri: redirectUri(), response_type: 'code', scope: 'openid email', prompt: 'select_account',
    state: started.state, nonce: started.nonce, code_challenge: s256(started.verifier), code_challenge_method: 'S256',
  }).toString();
  redirect(res, ask.href);
}

const claimsSchema = z.object({
  iss: z.string(), aud: z.string(), exp: z.number(), nonce: z.string(), email: z.email().max(254).transform((value) => value.toLowerCase()), email_verified: z.literal(true), hd: z.string().optional(),
});

/**
 * Trades the code for who the person is. The token comes from Google's own address over TLS and from nobody else, so its
 * signature proves nothing more (OpenID Connect Core, 3.1.3.7, step 6); what is in it is checked here.
 */
async function whoIs(code: string, { verifier, nonce }: Started): Promise<{ email: string; vouched: boolean }> {
  const google = client();
  if (!google) throw new HttpError(404, 'Not found');
  const response = await fetchService('Google', TOKEN_URL, {
    method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ grant_type: 'authorization_code', code, client_id: google.id, client_secret: google.secret, redirect_uri: redirectUri(), code_verifier: verifier }),
  });
  if (!response.ok) throw new Error(`Google refused the code (${response.status})`);
  const { id_token: token } = z.object({ id_token: z.string() }).parse(await response.json());
  const claims = claimsSchema.parse(JSON.parse(Buffer.from(token.split('.')[1] ?? '', 'base64url').toString('utf8')));
  if (!ISSUERS.includes(claims.iss) || claims.aud !== google.id || claims.exp * 1000 <= Date.now() || !same(claims.nonce, nonce)) throw new Error('The answer of Google is not for this sign-in');
  // Google speaks for its own addresses and for companies on Workspace. Any other address was proven to it once, and may
  // belong to someone else today.
  return { email: claims.email, vouched: claims.email.endsWith('@gmail.com') || Boolean(claims.hd) };
}

/** `GET /api/auth/google/callback?code=&state=` */
export async function googleCallback(req: IncomingMessage, res: ServerResponse, url: URL): Promise<void> {
  if (!googleReady()) throw new HttpError(404, 'Not found');
  const started = unseal(req, 'started');
  seal(res, null);
  if (!started || !same(url.searchParams.get('state') ?? '', started.state)) return toPage(res, { page: '', next: '' }, 'failed');
  const code = url.searchParams.get('code');
  if (!code) return toPage(res, started, url.searchParams.get('error') === 'access_denied' ? 'cancelled' : 'failed');
  try {
    limit(clientIp(req));
    const { email, vouched } = await whoIs(code, started);
    if (!vouched) return toPage(res, started, 'unproven');
    const user = await users().findOne({ email });
    if (!user) return toPage(res, started, 'unknown');
    const { token } = await open('google', user);
    seal(res, { kind: 'found', challenge: token, until: Date.now() + MINUTES * 60_000 });
    return toPage(res, started, 'done');
  } catch (error) {
    // Never what Google answered: it can hold a token.
    console.error('Sign-in with Google failed:', error instanceof z.ZodError ? 'an answer of another shape' : error instanceof Error ? error.message : 'unknown error');
    return toPage(res, started, 'failed');
  }
}

/** `POST /api/auth/google/finish`: the signed-in person, or `{ twoFactor }` when a code is needed first. Once. */
export async function finishGoogle(req: IncomingMessage, res: ServerResponse): Promise<PublicUser | SecondStep> {
  const found = unseal(req, 'found');
  seal(res, null);
  if (!found) throw expired();
  const challenge = await find(found.challenge, 'google');
  const user = await users().findOne({ _id: challenge.userId });
  // A new password in between ends it, like every other half sign-in.
  if (!user || sha256(user.passwordHash) !== challenge.mark || !(await close(challenge._id))) throw expired();
  return passed(req, res, user);
}
