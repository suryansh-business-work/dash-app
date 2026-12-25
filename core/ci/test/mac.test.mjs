import assert from 'node:assert/strict';
import { test } from 'node:test';
import { candidates, lostJobs, MOST_TRIES, noMachine } from '../lib/mac.mjs';

test('only the newest ended run of a workflow and branch starts again, and not for ever', () => {
  const run = (id, more = {}) => ({ id, workflow_id: 1, head_branch: 'main', event: 'push', status: 'completed', conclusion: 'cancelled', run_attempt: 1, ...more });
  const ids = (...runs) => candidates(runs).map((r) => r.id);
  assert.deepEqual(ids(run(5), run(4), run(3, { head_branch: 'staging', conclusion: 'failure' })), [5, 3]);
  assert.deepEqual(ids(run(6, { status: 'in_progress', conclusion: null }), run(5)), [], 'a newer one runs');
  assert.deepEqual(ids(run(5, { conclusion: 'success' }), run(4)), []);
  assert.deepEqual(ids(run(5, { run_attempt: MOST_TRIES })), []);
});

test('a job without a Mac is told from one that failed or was cancelled', () => {
  const job = (more) => ({ conclusion: 'cancelled', runner_id: 0, labels: ['macos-latest'], ...more });
  assert.equal(lostJobs([job(), job({ runner_id: 7, conclusion: 'failure' }), job({ labels: ['ubuntu-latest'] }), job({ conclusion: 'success' })]).length, 1);
  assert.ok(noMachine([{ message: 'The job was not acquired by Runner of type hosted even after multiple attempts' }]));
  assert.ok(!noMachine([{ message: 'The run was canceled by @somebody.' }, {}]));
});
