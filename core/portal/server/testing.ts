/**
 * Shared by the tests that need MongoDB, the running server or a mail server. Only tests import this.
 *
 *   PORTAL_MONGODB_URI       a replica set to test on; each test file uses a database of its own there and drops it
 *   PORTAL_TEST_DB_REQUIRED  1: fail instead of skipping when that MongoDB does not answer (CI)
 */
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import fs from 'node:fs';
import { createServer, type Server } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import type { TestContext } from 'node:test';
import { MongoClient } from 'mongodb';
import { PORTAL_DIR } from './config.ts';

/** Signs the portals' tokens in tests. It is not used anywhere else. */
export const TEST_KEY = '-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEIAMX1HJTrm16I7I3LRxumyR4tRs9rv8kjp+PY1FZQF58\n-----END PRIVATE KEY-----\n';
export const CATALOG_FILE = path.resolve(PORTAL_DIR, '..', 'platform', 'catalog', 'apps.json');

/** A new database on the configured MongoDB, so test files that run side by side never meet. */
export function testDbUri(name: string): string {
  const uri = new URL(process.env.PORTAL_MONGODB_URI ?? 'mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true');
  uri.pathname = `/portal_test_${name}_${randomUUID().slice(0, 8)}`;
  return uri.href;
}

/** Does MongoDB answer? If not, the test is skipped, or fails where it must not be. */
export async function mongoReady(t: TestContext, uri: string): Promise<boolean> {
  const probe = new MongoClient(uri, { serverSelectionTimeoutMS: 1500 });
  try {
    await probe.db().command({ ping: 1 });
    return true;
  } catch (error) {
    if (process.env.PORTAL_TEST_DB_REQUIRED === '1') throw error;
    t.skip('MongoDB is not running (npm run db:start)');
    return false;
  } finally {
    await probe.close().catch(() => undefined);
  }
}

/** Connects server/db.ts to PORTAL_MONGODB_URI (set it with [testDbUri] before importing anything) until the test ends. */
export async function connectTestDb(t: TestContext): Promise<boolean> {
  // A probe first: connectDb retries forever, which would keep the test process alive without MongoDB.
  if (!(await mongoReady(t, process.env.PORTAL_MONGODB_URI ?? ''))) return false;
  const { connectDb, dbStatus, getClient, getDb } = await import('./db.ts');
  connectDb();
  for (let i = 0; i < 1200 && !dbStatus().connected; i++) await new Promise((resolve) => setTimeout(resolve, 50));
  t.after(async () => {
    await getDb().dropDatabase();
    await getClient().close();
  });
  return true;
}

export type Reply = { status: number; headers: Headers; body: any; bytes: Buffer };
export type Person = { cookie: string; setCookie: string };
export type Call = (method: string, url: string, options?: { as?: Person; body?: unknown; ip?: string }) => Promise<Reply>;

const listen = (server: Server) => new Promise<number>((resolve, reject) => {
  server.once('error', reject).listen(0, '127.0.0.1', () => {
    const address = server.address();
    resolve(typeof address === 'object' && address ? address.port : 0);
  });
});

/** The signed-in person of a sign-in or sign-up answer. */
export function personOf(reply: Reply): Person {
  if (reply.status !== 200) throw new Error(`${reply.status} ${JSON.stringify(reply.body)}`);
  const set = reply.headers.getSetCookie();
  return { cookie: set.map((c) => c.split(';')[0]).join('; '), setCookie: set.join('\n') };
}

/** The real server as a process of its own: public mode, its own port, folder and database. Null: skipped. */
export async function startPortal(t: TestContext, name: string, env: NodeJS.ProcessEnv): Promise<{ call: Call; db: ReturnType<MongoClient['db']>; url: string } | null> {
  const uri = testDbUri(name);
  if (!(await mongoReady(t, uri))) return null;
  const mongo = new MongoClient(uri);
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), `portal-${name}-`));
  const keyFile = path.join(folder, 'sso.pem');
  fs.writeFileSync(keyFile, TEST_KEY);
  const probe = createServer();
  const port = await listen(probe);
  await new Promise((resolve) => probe.close(resolve));
  const child = spawn(process.execPath, ['server/index.ts'], {
    cwd: PORTAL_DIR, stdio: 'ignore',
    env: {
      ...process.env, PORTAL_PORT: String(port), PORTAL_BIND_HOST: '127.0.0.1', PORTAL_DATA_DIR: path.join(folder, 'data'), PORTAL_REPO_ROOT: folder,
      PORTAL_CATALOG_FILE: CATALOG_FILE, PORTAL_MONGODB_URI: uri, PORTAL_PUBLIC_ORIGIN: 'https://app.example.com', PORTAL_TRUST_PROXY: '1',
      PORTAL_SSO_PRIVATE_KEY_FILE: keyFile, PORTAL_AMQP_URL: '', PORTAL_SMTP_URL: '', ...env,
    },
  });
  t.after(async () => {
    const gone = new Promise((resolve) => child.once('exit', resolve));
    if (child.exitCode === null) {
      child.kill();
      await gone;
    }
    await mongo.db().dropDatabase();
    await mongo.close();
    fs.rmSync(folder, { recursive: true, force: true });
  });
  const call: Call = async (method, url, options = {}) => {
    const response = await fetch(`http://127.0.0.1:${port}${url}`, {
      method, redirect: 'manual',
      headers: {
        'x-portal-request': '1', 'x-real-ip': options.ip ?? '203.0.113.1',
        ...(options.as ? { cookie: options.as.cookie } : {}), ...(options.body === undefined ? {} : { 'content-type': 'application/json' }),
      },
      ...(options.body === undefined ? {} : { body: JSON.stringify(options.body) }),
    });
    const bytes = Buffer.from(await response.arrayBuffer());
    const json = response.headers.get('content-type')?.includes('json');
    return { status: response.status, headers: response.headers, bytes, body: json ? JSON.parse(bytes.toString('utf8')) : null };
  };
  for (let i = 0; ; i++) {
    const ready = await call('GET', '/api/auth/me').then((r) => r.body?.db?.connected === true, () => false);
    if (ready) return { call, db: mongo.db(), url: `http://127.0.0.1:${port}` };
    if (i >= 600) throw new Error('The portal did not start');
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

export type TestMail = { to: string; subject: string; text: string };

/** A mail server that keeps what it gets, but not the ones with a subject `without`. `next` waits for the mail after the ones already read. */
export async function startMailServer(t: TestContext, without = ''): Promise<{ url: string; mails: TestMail[]; next: () => Promise<TestMail> }> {
  const mails: TestMail[] = [];
  let read = 0;
  const server = createServer((socket) => {
    let buffer = '';
    let to = '';
    let inData = false;
    const say = (line: string) => socket.write(`${line}\r\n`);
    socket.on('error', () => undefined);
    socket.on('data', (chunk) => {
      buffer += chunk.toString('latin1');
      for (;;) {
        const end = buffer.indexOf(inData ? '\r\n.\r\n' : '\r\n');
        if (end < 0) return;
        const part = buffer.slice(0, end);
        buffer = buffer.slice(end + (inData ? 5 : 2));
        if (inData) {
          inData = false;
          const subject = /^Subject: (.*)$/m.exec(part)?.[1]?.trim() ?? '';
          if (!without || subject !== without) mails.push({ to, subject, text: plainText(part) });
          say('250 kept');
          continue;
        }
        const command = part.slice(0, 4).toUpperCase();
        if (command === 'RCPT') to = /<([^>]+)>/.exec(part)?.[1] ?? '';
        inData = command === 'DATA';
        say(inData ? '354 go on' : command === 'QUIT' ? '221 bye' : '250 ok');
      }
    });
    say('220 test');
  });
  const port = await listen(server);
  t.after(() => void server.close());
  return {
    url: `smtp://127.0.0.1:${port}`, mails,
    next: async () => {
      for (let i = 0; i < 200 && mails.length <= read; i++) await new Promise((resolve) => setTimeout(resolve, 50));
      const mail = mails[read++];
      if (!mail) throw new Error('No mail arrived');
      return mail;
    },
  };
}

/** The text part of a message, decoded. */
function plainText(message: string): string {
  const [, headers = '', body = ''] = /Content-Type: text\/plain([\s\S]*?)\r\n\r\n([\s\S]*?)\r\n--/.exec(message) ?? [];
  if (/base64/i.test(headers)) return Buffer.from(body, 'base64').toString('utf8');
  if (!/quoted-printable/i.test(headers)) return body;
  return Buffer.from(body.replace(/=\r\n/g, '').replace(/=([0-9A-F]{2})/g, (_, hex: string) => String.fromCharCode(Number.parseInt(hex, 16))), 'latin1').toString('utf8');
}
