// Starts the built app against a small stand-in for the device API, the way a person would use it on the first day.
// Run `npm run build` first. Nothing of the real computer is recorded: see fake.cjs.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright-core';
import { fakeServer } from './server.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
let server;
let app;
let data;

before(async () => {
  server = await fakeServer();
  data = await mkdtemp(join(tmpdir(), 'time-tracker-smoke-'));
  const { ELECTRON_RUN_AS_NODE: _, ...env } = process.env;
  app = await electron.launch({
    cwd: root, args: ['-r', join(root, 'smoke/fake.cjs'), ...(process.env.CI ? ['--no-sandbox'] : []), `--user-data-dir=${data}`, '.'],
    env: { ...env, TRACKER_API_URL: server.url, TRACKER_SIGN_IN_URL: server.url },
  });
});

after(async () => {
  await app?.close();
  await server?.stop();
  await rm(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
});

/** Waits until `check` gives something. */
async function until(what, check, ms = 30_000) {
  const end = Date.now() + ms;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > end) throw new Error(`Waited too long: ${what}`);
    await new Promise((done) => setTimeout(done, 100));
  }
}

async function files(dir) {
  const entries = await readdir(dir, { recursive: true, withFileTypes: true }).catch(() => []);
  return entries.filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name));
}

test('the first day: sign in, agree, record, send, stop', async () => {
  const page = await app.firstWindow();
  const problems = [];
  page.on('console', (message) => message.type() === 'error' && problems.push(message.text()));
  page.on('pageerror', (error) => problems.push(String(error)));
  const button = (name) => page.getByRole('button', { name, exact: true });

  // The window cannot reach Node, the network or another page.
  assert.equal(await page.evaluate(() => typeof window.require), 'undefined');
  assert.deepEqual(await page.evaluate(() => Object.keys(window.dashapp)), ['call', 'onState']);
  assert.equal(await page.evaluate((url) => fetch(url).then(() => 'reached', () => 'blocked'), server.url), 'blocked');
  assert.equal(await page.evaluate(() => window.open('https://example.com')), null);
  assert.equal((await page.evaluate(() => window.dashapp.call('open', { what: 'anything' }))).ok, false);
  problems.length = 0; // The two refusals above are errors in the console, as they should be.

  // Sign in through the browser.
  server.state.allowed = false;
  await button('Sign in with your browser').click();
  await page.getByText('BCDF-2345').waitFor();
  const opened = await until('the browser', () => app.evaluate(() => globalThis.smoke.opened[0]));
  assert.ok(opened.startsWith(`${server.url}/login/acme`));
  server.state.allowed = true;

  // Nothing is recorded before the person agrees.
  await page.getByRole('heading', { name: 'Before you track time with Acme' }).waitFor();
  assert.equal((await page.evaluate(() => window.dashapp.call('record.start', { project: null, task: null, note: '' }))).ok, false);
  assert.equal(server.seen.sessions.size, 0);
  await page.getByLabel('Your full name').fill('Ana Silva');
  await button('I agree').click();
  await page.getByText('Without one your time counts for Support.').waitFor();
  assert.equal(server.seen.name, 'Ana Silva');

  // Record.
  await page.getByLabel('Project').selectOption('p1');
  await page.getByLabel('Task').selectOption('t1');
  await page.getByLabel('What are you working on?').fill('Homepage');
  await button('Start').click();
  await button('Pause').waitFor();
  await app.evaluate(() => globalThis.smoke.press(42, 7));
  const interval = await until('an interval', () => [...server.seen.intervals.values()][0]);
  assert.deepEqual([interval.keys, interval.clicks], [42, 7]);
  assert.equal(interval.apps[0].name, 'Test Editor');

  // A screenshot arrives whole, and its file is gone.
  const shot = await until('a screenshot', () => [...server.seen.shots.values()].find(({ facts, parts }) => Buffer.concat([...parts.values()]).length === facts.size));
  const image = Buffer.concat([...shot.parts.values()]);
  assert.equal(createHash('sha256').update(image).digest('hex'), shot.facts.sha256);
  assert.deepEqual([...image.subarray(0, 2)], [0xff, 0xd8]);
  const session = [...server.seen.sessions.values()][0];
  assert.deepEqual([session.project, session.task, session.note, session.endedAt], ['p1', 't1', 'Homepage', null]);

  // Stop.
  await button('Stop').click();
  await button('Start').waitFor();
  await until('the end of the session', () => server.seen.sessions.get(session.id).endReason === 'stopped');
  await until('the queue to be empty', async () => (await files(join(data, 'queue'))).length === 0);

  // No sent body has a field for what was typed, and the log names no window and no token.
  const bodies = JSON.stringify(server.seen.calls.map(({ body }) => (Buffer.isBuffer(body) ? null : body)));
  assert.doesNotMatch(bodies, /keycode|rawcode|"typed"|"clipboard"/);
  const log = await readFile(join(data, 'logs/app.log'), 'utf8');
  assert.doesNotMatch(log, /dtk_|A window of the test|ana@|Homepage/);
  assert.deepEqual(problems, []);

  // Sign out.
  await button('Settings').click();
  await button('Sign out').click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Sign out' }).click();
  await button('Sign in with your browser').waitFor();
  assert.equal(server.seen.signedOut, true);
  assert.equal((await files(data)).some((file) => file.endsWith('account.json')), false);
});
