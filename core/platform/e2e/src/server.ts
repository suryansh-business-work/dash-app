/**
 * One real portal server: the built binary with its built web app, as in core/dashapp/deploy/docker-compose.yml, in a
 * database of its own. People sign in as in production, with the super-admin's `dashapp_sso` cookie: an Ed25519 JWT,
 * here signed with a key pair made for this run.
 */
import { spawn, type ChildProcess } from 'node:child_process';
import { generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { existsSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { MongoClient, type Db } from 'mongodb';
import { builtFiles } from './portals.ts';

export const MONGODB_URI = process.env.TEST_MONGODB_URI ?? 'mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true';
/** With a RabbitMQ the portal runs with events, as in production; without one it runs with events off. */
export const AMQP_URL = process.env.TEST_AMQP_URL || undefined;

export type Person = { email: string; name: string; admin?: boolean };

export type PortalServer = {
  id: string;
  url: string;
  db: Db;
  /** The `dashapp_sso` cookie value that signs `person` in. */
  signIn: (person: Person) => string;
  /** The operator's key to the portal's MCP address. */
  mcpToken: string;
  /** The server's log so far, for a failing test. */
  log: () => string;
  stop: () => Promise<void>;
};

const freePort = () => new Promise<number>((done, fail) => {
  const probe = createServer();
  probe.once('error', fail);
  probe.listen(0, '127.0.0.1', () => {
    const address = probe.address();
    probe.close(() => (address && typeof address === 'object' ? done(address.port) : fail(new Error('no free port'))));
  });
});

const base64url = (value: object) => Buffer.from(JSON.stringify(value)).toString('base64url');

/** The keys deploy.sh writes into the portals' env files; each portal reads only its own. */
function secrets(): Record<string, string> {
  const key = () => randomBytes(32).toString('base64');
  const list = join(tmpdir(), `e2e-secrets-${process.pid}.list`);
  writeFileSync(list, 'platform/crm.env:MCP_TOKEN=not-a-real-token-only-for-tests\n');
  return {
    INTEGRATIONS_KEY: key(), HR_SEAL_KEY: key(), ADMIN_SEAL_KEY: key(), FINANCE_SEAL_KEY: key(), BANK_TRANSIT_KEY: key(), PAYOUT_TRANSIT_KEY: key(),
    PAYMENTS_KEY: key(), MCP_TOKEN: key(),
    TECH_SECRETS_FILE: list,
  };
}

async function health(url: string): Promise<{ status: string; events: string } | null> {
  try {
    const answer = await fetch(`${url}/health`);
    return answer.ok ? (await answer.json() as { status: string; events: string }) : null;
  } catch {
    return null;
  }
}

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** Another program may take the free port before the server does: then the server says so, and the next port is tried. */
const PORT_TAKEN = /address already in use|os error 10048|os error 98|EADDRINUSE/i;

export async function startPortal(id: string, tries = 3): Promise<PortalServer> {
  const { binary, web } = builtFiles(id);
  for (const file of [binary, join(web, 'index.html')]) {
    if (!existsSync(file)) throw new Error(`${file} is missing: build the portal first (e2e/README.md)`);
  }
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const port = await freePort();
  const url = `http://localhost:${port}`;
  const name = `e2e_${id}_${randomBytes(4).toString('hex')}`;
  const client = await MongoClient.connect(MONGODB_URI);
  const output: string[] = [];
  const keys = secrets();
  const child: ChildProcess = spawn(binary, [], {
    env: {
      PATH: process.env.PATH, SystemRoot: process.env.SystemRoot, TEMP: process.env.TEMP,
      ...keys,
      PORT: String(port), STATIC_DIR: web, PUBLIC_ORIGIN: url, RUST_LOG: 'warn',
      APP_URL_PATTERN: 'http://localhost:1/{id}', SUPERADMIN_URL: 'http://localhost:1/superadmin',
      SSO_PUBLIC_KEY: publicKey.export({ type: 'spki', format: 'pem' }).toString(),
      MONGODB_URI, MONGODB_DB: name,
      ...(AMQP_URL ? { AMQP_URL } : {}),
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  for (const stream of [child.stdout, child.stderr]) stream?.on('data', (chunk: Buffer) => output.push(chunk.toString()));
  const log = () => output.join('').slice(-6000);

  const stop = async () => {
    if (child.exitCode === null) {
      const gone = new Promise((done) => child.once('exit', done));
      child.kill();
      await gone;
    }
    await client.db(name).dropDatabase();
    await client.close();
  };

  const deadline = Date.now() + 90_000;
  for (;;) {
    const answer = await health(url);
    if (answer && (!AMQP_URL || answer.events === 'ok')) break;
    if (child.exitCode !== null || Date.now() > deadline) {
      await stop();
      if (tries > 1 && PORT_TAKEN.test(log())) return startPortal(id, tries - 1);
      throw new Error(`the ${id} portal did not start:\n${log()}`);
    }
    await pause(100);
  }

  const signIn = ({ email, name: called, admin = false }: Person) => {
    const now = Math.floor(Date.now() / 1000);
    const body = [
      base64url({ alg: 'EdDSA', typ: 'JWT' }),
      base64url({ iss: 'app.dashapp.cloud', aud: 'dashapp-portals', sub: email, email, name: called, adm: admin, iat: now, exp: now + 4 * 3600 }),
    ].join('.');
    return `${body}.${sign(null, Buffer.from(body), privateKey).toString('base64url')}`;
  };
  return { id, url, db: client.db(name), signIn, mcpToken: keys.MCP_TOKEN!, log, stop };
}
