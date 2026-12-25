#!/usr/bin/env node
// GitHub cancels a job that gets no Mac within 15 minutes, and the run is red although nothing is wrong. This starts
// such jobs again, for the newest run of each workflow and branch, until they get one (.github/workflows/mac-again.yml).
import process from 'node:process';
import { run } from './lib/github.mjs';
import { candidates, lostJobs, noMachine } from './lib/mac.mjs';

const api = (...args) => run('gh', ['api', ...args]);
const read = (path) => JSON.parse(api(`repos/{owner}/{repo}/${path}`));

let again = 0;
for (const one of candidates(read('actions/runs?per_page=100').workflow_runs)) {
  const jobs = read(`actions/runs/${one.id}/jobs?per_page=100`).jobs;
  const lost = lostJobs(jobs).filter((job) => noMachine(read(`check-runs/${job.id}/annotations`)));
  if (lost.length === 0) continue;
  if (!process.argv.includes('--dry-run')) api('-X', 'POST', `repos/{owner}/{repo}/actions/runs/${one.id}/rerun-failed-jobs`);
  console.log(`${one.name} on ${one.head_branch} (try ${one.run_attempt}): ${lost.map((j) => j.name).join(', ')} got no Mac and starts again.`);
  again += 1;
}
if (again === 0) console.log('No run waits for a Mac.');
