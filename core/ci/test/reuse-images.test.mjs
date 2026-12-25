/** What did not change is not built again, and an image Docker Hub refuses for a moment is asked for again. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('../reuse-images.sh', import.meta.url));

/** Runs the script with a docker that answers by the image's name: `busy` is refused twice, `gone` is not there, `never` is always refused. */
function reuse(from, images) {
  const dir = mkdtempSync(join(tmpdir(), 'reuse-'));
  const log = join(dir, 'log');
  writeFileSync(log, '');
  writeFileSync(join(dir, 'docker'), `#!/usr/bin/env bash
echo "$5 $6" >> "${log}"
case "$6" in
  gone:*) echo "ERROR: $6: not found" >&2; exit 1 ;;
  never:*) echo "ERROR: 429 Too Many Requests" >&2; exit 1 ;;
  busy:*) [ "$(grep -c ' busy:' "${log}")" -ge 3 ] || { echo "ERROR: 429 Too Many Requests" >&2; exit 1; } ;;
esac
`);
  chmodSync(join(dir, 'docker'), 0o755);
  const run = spawnSync('bash', [script, from, 'new', ...images], { encoding: 'utf8', env: { ...process.env, PATH: `${dir}${delimiter}${process.env.PATH}`, REUSE_WAIT: '0' } });
  assert.equal(run.status, 0, run.stderr);
  return { build: run.stdout.trim().split('\n').filter(Boolean), said: run.stderr, asked: readFileSync(log, 'utf8').trim().split('\n').filter(Boolean) };
}

test('an image that is there gets the new tag', () => {
  const { build, asked } = reuse('old', ['api']);
  assert.deepEqual(build, []);
  assert.deepEqual(asked, ['api:new api:old']);
});

test('one that is missing is built, without asking twice', () => {
  const { build, asked, said } = reuse('old', ['api', 'gone']);
  assert.deepEqual(build, ['gone']);
  assert.equal(asked.length, 2);
  assert.match(said, /^gone: ERROR: gone:old: not found/);
});

test('one that Docker Hub refuses is asked for again, four times at most', () => {
  const { build, asked, said } = reuse('old', ['busy', 'never']);
  assert.deepEqual(build, ['never']);
  assert.equal(asked.filter((a) => a.includes(' busy:')).length, 3);
  assert.equal(asked.filter((a) => a.includes(' never:')).length, 4);
  assert.match(said, /429 Too Many Requests/);
});

test('without a passed commit everything is built', () => {
  assert.deepEqual(reuse('', ['api', 'website']), { build: ['api', 'website'], said: '', asked: [] });
});
