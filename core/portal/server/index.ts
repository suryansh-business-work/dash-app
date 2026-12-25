import fs from 'node:fs';
import http, { type IncomingMessage, type ServerResponse } from 'node:http';
import path from 'node:path';
import { startDeletions } from './account/deletion.ts';
import { setupNeeded } from './account/orgSecurity.ts';
import { currentSession, refreshSso, requireUserDoc, signOut } from './auth.ts';
import { DEV_PORT, DIST_DIR, HOST, PORT } from './config.ts';
import { connectDb } from './db.ts';
import { importExistingApps, loadJobs } from './jobs.ts';
import { startEvents } from './platform/events.ts';
import { startMemberChanges } from './platform/memberChanges.ts';
import { loginPageFor } from './platform/portalLooks.ts';
import { safeReturn } from './platform/sso.ts';
import { startSuperAdminSync } from './platform/superAdmins.ts';
import { requirePlatformAdmin } from './platform/tenants.ts';
import { PUBLIC_MODE, trustedHostsAndOrigins } from './publicMode.ts';
import { HANDLED, routes } from './routes.ts';
import { HttpError } from './validate.ts';

const MAX_BODY_BYTES = 3 * 1024 * 1024;
const { hosts: ALLOWED_HOSTS, origins: ALLOWED_ORIGINS } = trustedHostsAndOrigins(PUBLIC_MODE, [PORT, DEV_PORT]);
const CONTENT_TYPES: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml',
  '.png': 'image/png', '.ico': 'image/x-icon', '.json': 'application/json', '.woff2': 'font/woff2',
};
const SECURITY_HEADERS = {
  'x-content-type-options': 'nosniff',
  'referrer-policy': 'no-referrer',
  'content-security-policy': "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'",
};

function sendJson(res: ServerResponse, status: number, data: unknown): void {
  res.writeHead(status, { ...SECURITY_HEADERS, 'content-type': 'application/json', 'cache-control': 'no-store' });
  res.end(JSON.stringify(data));
}

/** Blocks DNS-rebinding and cross-site requests: only the portal's own pages (local, or the public origin) may call the API. */
function assertTrustedRequest(req: IncomingMessage, signed: boolean): void {
  if (!ALLOWED_HOSTS.has(req.headers.host ?? '')) throw new HttpError(403, 'Unknown host');
  if (req.method === 'GET' || req.method === 'HEAD' || signed) return;
  if (req.headers['x-portal-request'] !== '1') throw new HttpError(403, 'Missing portal request header');
  const origin = req.headers.origin;
  if (origin && !ALLOWED_ORIGINS.has(origin)) throw new HttpError(403, 'Cross-site request blocked');
}

async function readBody(req: IncomingMessage, signed: boolean): Promise<unknown> {
  if (req.method === 'GET' || req.method === 'HEAD') return undefined;
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of req) {
    size += (chunk as Buffer).length;
    if (size > MAX_BODY_BYTES) throw new HttpError(413, 'Request body is too large');
    chunks.push(chunk as Buffer);
  }
  if (signed) return Buffer.concat(chunks);
  if (size === 0) return undefined;
  try {
    return JSON.parse(Buffer.concat(chunks).toString('utf8'));
  } catch {
    throw new HttpError(400, 'Request body must be JSON');
  }
}

function serveStatic(res: ServerResponse, pathname: string): void {
  const indexFile = path.join(DIST_DIR, 'index.html');
  if (!fs.existsSync(indexFile)) {
    res.writeHead(503, { 'content-type': 'text/plain; charset=utf-8' });
    res.end('The portal UI is not built yet. Run "npm start" in core/portal.');
    return;
  }
  let decoded: string;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    decoded = '/';
  }
  const requested = path.resolve(DIST_DIR, `.${decoded}`);
  const insideDist = requested.startsWith(DIST_DIR + path.sep);
  const file = insideDist && fs.existsSync(requested) && fs.statSync(requested).isFile() ? requested : indexFile;
  const immutable = file !== indexFile && file.includes(`${path.sep}assets${path.sep}`);
  res.writeHead(200, {
    ...SECURITY_HEADERS,
    'content-type': CONTENT_TYPES[path.extname(file)] ?? 'application/octet-stream',
    'cache-control': immutable ? 'public, max-age=31536000, immutable' : 'no-cache',
  });
  fs.createReadStream(file).pipe(res);
}

/**
 * GET /sso?return=<portal URL>: a portal sends people here when its sign-in cookie is missing. Signed in: refresh the
 * cookie and go back. Not signed in: sign in first, then come back here.
 */
async function ssoRedirect(req: IncomingMessage, res: ServerResponse, url: URL): Promise<void> {
  const back = safeReturn(url.searchParams.get('return'), PUBLIC_MODE.origin !== null);
  const open = await currentSession(req);
  const again = encodeURIComponent(`/sso${back ? `?return=${encodeURIComponent(back)}` : ''}`);
  let location = `/signin?next=${again}`;
  if (!open && back) location = await loginPageFor(back).then((page) => (page ? `${page}&next=${again}` : location), () => location);
  // Their organization waits for a second step: set it up, then come back here.
  if (open) location = (await refreshSso(res, open.user, open.session)) ? `/?next=${again}` : back ?? '/';
  res.writeHead(302, { ...SECURITY_HEADERS, location, 'cache-control': 'no-store' });
  res.end();
}

async function handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
  const url = new URL(req.url ?? '/', `http://${HOST}:${PORT}`);
  try {
    const match = routes
      .map((route) => ({ route, result: route.pattern.exec(url.pathname) }))
      .find(({ route, result }) => result && route.method === req.method);
    const signed = match?.route.signed === true;
    assertTrustedRequest(req, signed);
    if (req.method === 'GET' && url.pathname === '/sso') {
      await ssoRedirect(req, res, url);
      return;
    }
    if (req.method === 'GET' && url.pathname === '/signout') {
      await signOut(req, res);
      res.writeHead(302, { ...SECURITY_HEADERS, location: '/signin', 'cache-control': 'no-store' });
      res.end();
      return;
    }
    if (!url.pathname.startsWith('/api/')) {
      serveStatic(res, url.pathname);
      return;
    }
    if (!match?.result) throw new HttpError(404, 'Not found');
    if (!match.route.public) {
      const user = await requireUserDoc(req);
      if (!match.route.member) requirePlatformAdmin(user.email);
      if (!match.route.setup && (await setupNeeded(user))) throw new HttpError(403, 'Set up two-step sign-in first');
    }
    const body = await readBody(req, signed);
    const data = await match.route.handler({ req, res, url, params: match.result.slice(1), body });
    if (data !== HANDLED) sendJson(res, 200, data);
  } catch (error) {
    if (res.headersSent) {
      res.end();
      return;
    }
    if (error instanceof HttpError) {
      sendJson(res, error.status, { error: error.message });
    } else {
      console.error(error);
      sendJson(res, 500, { error: error instanceof Error ? error.message : 'Unexpected error' });
    }
  }
}

loadJobs();
const imported = importExistingApps();
if (imported.length > 0) console.log(`Imported ${imported.length} app(s) from apps/: ${imported.map((job) => job.slug).join(', ')}`);
startSuperAdminSync();
connectDb();
startMemberChanges();
startDeletions();
startEvents();
http.createServer((req, res) => void handle(req, res)).listen(PORT, HOST, () => {
  console.log(`Standards portal running at ${PUBLIC_MODE.origin ?? `http://localhost:${PORT}`} (listening on ${HOST}:${PORT})`);
});
