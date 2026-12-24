// Makes a new organization portal: its catalog entry and port, a definition to start from, its Rust server and web app,
// and every list outside its folder (image build, compose, nginx, deploy scripts, DNS and README tables).
//   node scripts/new-portal.mjs fleet --name "Fleet" --group operations --summary "Delivery jobs, riders and …"
//   node scripts/new-portal.mjs --sync      only brings those lists up to date with catalog/apps.json
// Then: draw its icon in ui/src/shell/appIcons.json and core/portal/src/components/platform/appIcons.tsx, name what it
// owns in catalog/capabilities.json, write portal.json, `cargo build` and `npm install` (they update the lock files).
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { PLACES, addToCatalog, newApp, starter } from './lib/portals.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const catalogFile = join(root, 'catalog/apps.json');
const read = (file) => readFileSync(file, 'utf8');

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { name: { type: 'string' }, group: { type: 'string' }, summary: { type: 'string' }, sync: { type: 'boolean' } },
});

if (!values.sync) {
  let app;
  try {
    app = newApp(JSON.parse(read(catalogFile)), { id: positionals[0], ...values });
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
  writeFileSync(catalogFile, addToCatalog(read(catalogFile), app));
  const dir = join(root, 'portals', app.id);
  mkdirSync(dir, { recursive: true });
  if (!existsSync(join(dir, 'portal.json'))) writeFileSync(join(dir, 'portal.json'), `${JSON.stringify(starter(app), null, 2)}\n`);
  if (!existsSync(join(dir, 'README.md'))) writeFileSync(join(dir, 'README.md'), `# ${app.name} portal\n\n\`${app.id}.dashapp.cloud\`: ${app.summary}\n`);
  console.log(`${app.name} is on port ${app.port}.`);
}

const { apps } = JSON.parse(read(catalogFile));
for (const [path, update] of Object.entries(PLACES)) {
  const file = join(root, '..', path);
  const now = read(file);
  const next = update(now, apps);
  if (next !== now) {
    writeFileSync(file, next);
    console.log(`Updated core/${path}`);
  }
}
// Only the new portal's web app: others carry edits of their own.
const id = values.sync ? null : positionals[0];
for (const args of id ? [['gen-servers.mjs'], ['gen-web.mjs', id]] : []) {
  const run = spawnSync(process.execPath, [join(root, 'scripts', args[0]), ...args.slice(1)], { stdio: 'inherit' });
  if (run.status) process.exit(run.status);
}
