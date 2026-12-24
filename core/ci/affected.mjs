#!/usr/bin/env node
// Plans a run of dashapp-deploy.yml: compares HEAD with the newest commit in its history that already passed, and writes
// what to test and build to GITHUB_OUTPUT. Without such a commit, or on a manual run, everything runs.
//   node core/ci/affected.mjs            in GitHub Actions (needs GH_TOKEN and the whole git history)
//   node core/ci/affected.mjs <commit>   on a machine: what changed since that commit
import { appendFileSync, existsSync, readdirSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import process from 'node:process';
import { affected, shards } from './lib/affected.mjs';

const run = (cmd, args) => execFileSync(cmd, args, { encoding: 'utf8', maxBuffer: 1 << 28 }).trim();
const ok = (cmd, args) => {
  try {
    execFileSync(cmd, args, { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
};

/** The newest pushed commit whose whole run passed and that HEAD already contains. */
function lastGreen() {
  if (process.env.GITHUB_EVENT_NAME === 'workflow_dispatch') return null;
  const runs = run('gh', ['api', `repos/${process.env.GITHUB_REPOSITORY}/actions/workflows/dashapp-deploy.yml/runs?status=success&event=push&per_page=50`,
    '--jq', '.workflow_runs[].head_sha']).split('\n').filter(Boolean);
  return runs.find((sha) => ok('git', ['merge-base', '--is-ancestor', sha, 'HEAD'])) ?? null;
}

const base = process.argv[2] ?? lastGreen();
const files = base ? run('git', ['diff', '--name-only', '--no-renames', base, 'HEAD']).split('\n').filter(Boolean) : null;
const portals = readdirSync('core/platform/portals', { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name).sort();
const dirs = (path) => (existsSync(path) ? readdirSync(path, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name).sort() : []);
const workers = dirs('core/platform/workers');
const plan = affected(files, portals, workers);
const { tests, images } = plan;

const out = {
  base: base ?? '',
  api: tests.api, website: tests.website, sso: tests.sso, client_app: tests.client_app, laundry_app: tests.laundry_app, tracker_app: tests.tracker_app, meeting_capture: tests.meeting_capture,
  infra: tests.infra,
  has_rust: tests.rust.length > 0,
  rust: tests.rust.map((u) => (u === 'engine' ? 'portal-engine' : u.startsWith('worker-') ? u : `portal-${u}`)).join(' '),
  rust_shards: JSON.stringify({ include: shards(tests.rust, 4, (u) => (u === 'engine' || u === 'crm' ? 4 : 1), 4) }),
  has_web: tests.web.length > 0,
  web_shards: JSON.stringify({ include: shards(tests.web, 5, (u) => (['ui', 'crm', 'hr'].includes(u) ? 3 : 1), 4) }),
  image_api: images.api, image_website: images.website, image_sso: images.sso,
  image_portals: JSON.stringify(images.portals),
  all_portals: JSON.stringify(portals),
  image_workers: JSON.stringify(images.workers),
  all_workers: JSON.stringify(workers),
  e2e: plan.e2e,
  portal_e2e: plan.portal_e2e.join(' '),
  portal_e2e_shards: JSON.stringify(shards(plan.portal_e2e, 4, () => 1, 4).map((s, i, all) => `${i + 1}/${all.length}`)),
};
const text = Object.entries(out).map(([k, v]) => `${k}=${v}`).join('\n');
console.log(`Compared with ${base ?? 'nothing: everything runs'}\n${text}`);
if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `${text}\n`);
