import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { PLACES, addToCatalog, newApp, starter } from '../../platform/scripts/lib/portals.mjs';

const read = (path) => readFileSync(fileURLToPath(new URL(`../../${path}`, import.meta.url)), 'utf8');
const text = read('platform/catalog/apps.json');
const catalog = JSON.parse(text);
const ask = { id: 'zebra', name: 'Zebra', group: 'operations', summary: 'Looks after "zebras".' };

test('every list outside the portals already has every portal of the catalog', () => {
  for (const [path, update] of Object.entries(PLACES)) assert.equal(update(read(path), catalog.apps), read(path), path);
});

test('a new portal gets the next port and one line in the catalog', () => {
  const app = newApp(catalog, ask);
  assert.equal(app.port, Math.max(...catalog.apps.map((a) => a.port)) + 1);
  const after = addToCatalog(text, app);
  assert.deepEqual(JSON.parse(after).apps, [...catalog.apps, app]);
  assert.equal(after.split('\n').length, text.split('\n').length + 1);
});

test('a new portal reaches every list, once', () => {
  const app = newApp(catalog, ask);
  const apps = [...catalog.apps, app];
  for (const [path, update] of Object.entries(PLACES)) {
    const once = update(read(path), apps);
    assert.ok(once.includes(path.endsWith('ci-deploy.sh') ? String(app.port) : 'zebra'), path);
    assert.equal(update(once, apps), once, `${path} again`);
  }
  assert.match(PLACES['dashapp/deploy/docker-compose.yml'](read('dashapp/deploy/docker-compose.yml'), apps), new RegExp(`portal-zebra:\\n(.*\\n){4}.*127\\.0\\.0\\.1:${app.port}:8080`));
});

test('a wrong ask is refused, and a file that changed its shape stops the script', () => {
  for (const bad of [{ id: 'Zebra' }, { id: 'crm' }, { name: '' }, { group: 'nope' }]) assert.throws(() => newApp(catalog, { ...ask, ...bad }));
  assert.throws(() => PLACES['dashapp/deploy/deploy.sh']('nothing here', catalog.apps), /Cannot find/);
  assert.throws(() => addToCatalog('{}', ask), /Cannot find/);
});

test('the definition to start from has one module, a featured figure and the overview first', () => {
  const d = starter(newApp(catalog, ask));
  assert.equal(d.modules.length, 1);
  assert.ok(d.kpis[0].featured);
  assert.equal(d.sections[0].kind, 'overview');
});
