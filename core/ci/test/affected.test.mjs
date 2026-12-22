import assert from 'node:assert/strict';
import { test } from 'node:test';
import { affected, shards } from '../lib/affected.mjs';

const PORTALS = ['admin', 'client', 'crm', 'hr'];

test('without a green commit everything is tested and built', () => {
  const p = affected(null, PORTALS);
  assert.deepEqual(p.tests.rust, ['engine', ...PORTALS]);
  assert.deepEqual(p.images, { api: true, website: true, sso: true, portals: PORTALS });
  assert.equal(p.e2e, true);
});

test('a change in one portal runs and builds only that portal', () => {
  const p = affected(['core/platform/portals/crm/web/src/Lead.tsx'], PORTALS);
  assert.deepEqual(p.tests, {
    api: false, website: false, sso: false, client_app: false, laundry_app: false, infra: false, rust: ['crm'], web: ['crm'],
  });
  assert.deepEqual(p.images, { api: false, website: false, sso: false, portals: ['crm'] });
  assert.equal(p.e2e, false);
  assert.deepEqual(p.portal_e2e, ['crm']);
});

test('a change in the browser tests runs them for every portal and builds nothing', () => {
  const p = affected(['core/platform/e2e/src/audit.ts'], PORTALS);
  assert.deepEqual([p.portal_e2e, p.images.portals, p.tests.web, p.tests.rust], [PORTALS, [], [], []]);
  assert.deepEqual(affected(['core/dashapp/server/src/main.rs'], PORTALS).portal_e2e, []);
});

test('the engine touches every server, the shared UI every web app, and both every portal image', () => {
  const engine = affected(['core/platform/engine/src/http.rs'], PORTALS);
  assert.deepEqual(engine.tests.rust, ['engine', ...PORTALS]);
  assert.deepEqual(engine.tests.web, []);
  assert.deepEqual(engine.images.portals, PORTALS);
  const ui = affected(['core/platform/ui/src/List.tsx'], PORTALS);
  assert.deepEqual(ui.tests.rust, []);
  assert.deepEqual(ui.tests.web, ['ui', ...PORTALS]);
  assert.deepEqual(ui.images.portals, PORTALS);
});

test('the catalogue reaches the sign-in portal and the deployment checks too', () => {
  const p = affected(['core/platform/catalog/apps.json'], PORTALS);
  assert.equal(p.tests.sso && p.tests.infra && p.images.sso, true);
});

test('documents change nothing, and a pipeline change tests everything but rebuilds nothing', () => {
  const docs = affected(['core/platform/README.md', 'core/platform/docs/duncit-port/a.md', 'core/dashapp/docs/x.md'], PORTALS);
  assert.deepEqual(docs.tests.rust, []);
  assert.deepEqual(docs.images, { api: false, website: false, sso: false, portals: [] });
  const ci = affected(['.github/workflows/dashapp-deploy.yml'], PORTALS);
  assert.deepEqual(ci.tests.web, ['ui', ...PORTALS]);
  assert.deepEqual(ci.images, { api: false, website: false, sso: false, portals: [] });
  assert.equal(ci.e2e, true);
});

test('a portal whose name starts like another one is not mixed up with it', () => {
  assert.deepEqual(affected(['core/platform/portals/hr/portal.json'], ['h', 'hr', 'hrx']).tests.rust, ['hr']);
});

test('shards hold every unit once and stay within the limit', () => {
  const units = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'big'];
  const s = shards(units, 3, (u) => (u === 'big' ? 4 : 1), 3);
  assert.equal(s.length, 3);
  assert.deepEqual(s.flatMap((x) => x.units.split(' ')).sort(), [...units].sort());
  assert.deepEqual(shards([], 3), []);
  assert.equal(shards(['a'], 4).length, 1);
});

test('the laundry apps run when their folder or the shared SDUI changes, not for the rest of the portal', () => {
  const app = affected(['core/platform/portals/laundry/app/composeApp/src/commonMain/kotlin/cloud/dashapp/laundry/App.kt'], ['laundry']);
  assert.deepEqual([app.tests.laundry_app, app.tests.client_app, app.tests.rust], [true, false, ['laundry']]);
  assert.equal(affected(['core/platform/sdui/kotlin/sdui-core/src/commonMain/kotlin/cloud/dashapp/sdui/Schema.kt'], ['laundry']).tests.laundry_app, true);
  assert.equal(affected(['core/platform/portals/laundry/server/src/screens.rs'], ['laundry']).tests.laundry_app, false);
  assert.equal(affected(['core/platform/portals/laundry/app/README.md'], ['laundry']).tests.laundry_app, false);
  assert.equal(affected(null, ['laundry']).tests.laundry_app, true);
});
