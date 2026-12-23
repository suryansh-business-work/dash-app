import assert from 'node:assert/strict';
import { test } from 'node:test';
import { collectMessages, costUsd, findRates, loadPricing, attribute, buildWindows, modelNames, addModels } from '../lib/ai-cost.mjs';
import { belowFloor, rustUnits, testsPassed } from '../lib/coverage.mjs';
import { areaOf, counts, linesByArea, regressions, withoutImports } from '../lib/duplication.mjs';
import { cargoFindings, judge, npmFindings } from '../lib/security.mjs';

test('duplicated lines are counted once per file and area', () => {
  const clone = (a, b) => ({ firstFile: { name: a, start: 1, end: 10 }, secondFile: { name: b, start: 5, end: 14 } });
  const areas = linesByArea([
    clone('core/platform/portals/crm/web/src/a.ts', 'core/platform/ui/src/b.ts'),
    clone('core/platform/portals/crm/web/src/a.ts', 'core\\portal\\src\\c.ts'),
  ]);
  assert.deepEqual(areas, { portal: 10, 'portals/crm': 10, ui: 10 });
  assert.deepEqual(regressions(areas, { areas: { ui: 10, portal: 4 } }), [{ area: 'portals/crm', now: 10, was: 0 }, { area: 'portal', now: 10, was: 4 }]);
  assert.equal(areaOf('core/platform/engine/src/http.rs'), 'engine');
  assert.deepEqual(['core/a/x.ts', 'core/a/x.test.ts', 'core/a/src/tests/x.rs', 'core/a/src/tests.rs', 'core/a/x.png'].map(counts), [true, false, false, false, false]);
});

test('lists of imports are no repeated code, and every line keeps its number', () => {
  const rust = 'use crate::a::{\n    b, c,\n};\npub(crate) use d::e;\nfn used() {\n    use_it();\n}\n';
  assert.equal(withoutImports('x.rs', rust), '\n\n\n\nfn used() {\n    use_it();\n}\n');
  const ts = "import './a.css';\nimport type {\n  B,\n} from 'b';\nexport const c = 'import';\nconst d = await import('d');\n";
  assert.equal(withoutImports('x.tsx', ts), "\n\n\n\nexport const c = 'import';\nconst d = await import('d');\n");
});

test('high advisories and secrets stop, moderate ones and accepted ones do not', () => {
  const via = (n, severity) => ({ url: `https://github.com/advisories/${n}`, name: 'lib', severity });
  const npm = npmFindings({ vulnerabilities: { a: { via: [via('G-1', 'moderate'), 'b'] }, b: { via: [via('G-1', 'moderate'), via('G-2', 'high')] } } });
  assert.deepEqual(npm.map((f) => f.id), ['G-1', 'G-2']);
  const cargo = cargoFindings({ vulnerabilities: { list: [{ advisory: { id: 'RUSTSEC-1' }, package: { name: 'x' } }] } });
  const all = { findings: [...npm, ...cargo], secrets: 0, today: '2026-12-19' };
  assert.equal(judge({ ...all, accepted: [] }).passed, false);
  const accepted = [{ id: 'G-2', until: '2027-01-01' }, { id: 'RUSTSEC-1', until: '2027-01-01' }];
  const fine = judge({ ...all, accepted });
  assert.deepEqual([fine.passed, fine.high, fine.moderate, fine.accepted], [true, 0, 1, 2]);
  assert.equal(judge({ ...all, accepted, today: '2027-02-01' }).passed, false, 'an agreement ends');
  assert.equal(judge({ ...all, accepted, secrets: 1 }).passed, false);
});

test('Rust coverage counts a crate by its own files, without its tests', () => {
  const file = (filename, covered, count) => ({ filename, summary: { lines: { covered, count } } });
  const report = { data: [{ files: [
    file('/w/core/platform/portals/crm/server/src/lead.rs', 8, 10),
    file('/w/core/platform/portals/crm/server/src/tests.rs', 50, 50),
    file('/w/core/platform/portals/crm/server/src/tests/a.rs', 50, 50),
    file('/w/core/platform/portals/crm/server/src/ai_tests.rs', 50, 50),
    file('/w/core/platform/portals/tests/server/src/bugs.rs', 3, 4),
    file('/w/core/platform/engine/src/http.rs', 1, 100),
  ] }] };
  const u = rustUnits(report, ['crm', 'tests']);
  assert.deepEqual(u, { 'rust/crm': { covered: 8, total: 10 }, 'rust/tests': { covered: 3, total: 4 } });
  assert.equal(belowFloor(u, { crm: 80 }).length, 0);
  assert.equal(belowFloor(u, { crm: 80.5 })[0].percent, 80);
  const log = '\u001b[1m\u001b[92m     Running\u001b[0m unittests src/main.rs (target/llvm-cov-target/debug/build/portal-crm/0123456789abcdef/out/portal_crm-0123456789abcdef)\ntest result: \u001b[32mok\u001b[0m. 56 passed; 0 failed;\n';
  assert.deepEqual(testsPassed(log), { crm: 56 });
});

test('a worker of the platform is its own Rust unit, named worker-<id>', () => {
  const file = (filename, covered, count) => ({ filename, summary: { lines: { covered, count } } });
  const report = { data: [{ files: [
    file('/w/core/platform/workers/reel-render/src/plan.rs', 9, 10),
    file('/w/core/platform/workers/reel-render/src/tests.rs', 50, 50),
    file('/w/core/platform/engine/src/workers.rs', 1, 10),
  ] }] };
  assert.deepEqual(rustUnits(report, ['worker-reel-render']), { 'rust/worker-reel-render': { covered: 9, total: 10 } });
  const log = '     Running unittests src/main.rs (target/llvm-cov-target/debug/deps/worker_reel_render-0123456789abcdef)\ntest result: ok. 20 passed; 0 failed;\n';
  assert.deepEqual(testsPassed(log), { 'worker-reel-render': 20 });
});

test('a message written in several rows is paid once', () => {
  const row = (out) => JSON.stringify({ type: 'assistant', timestamp: '2026-12-19T10:00:00Z', message: { id: 'm1', model: 'claude-opus-5-5', usage: { input_tokens: 10, output_tokens: out } } });
  const messages = collectMessages([row(5), row(100), '{"usage" broken'].join('\n'));
  assert.equal(messages.size, 1);
  const pricing = loadPricing();
  const m = messages.get('m1');
  const rates = findRates('claude-opus-5-5', pricing);
  assert.equal(costUsd(m.tokens, m.model, pricing), (10 * rates.input + 100 * rates.output) / 1e6);
  assert.equal(costUsd(m.tokens, 'other', pricing), null);
  const windows = buildWindows([{ sha: 'a', committedMs: m.ts - 5000 }, { sha: 'b', committedMs: m.ts + 5000 }], m.ts - 60000);
  const totals = attribute([m], windows, pricing);
  assert.deepEqual([totals.get('a').messages, totals.get('b').messages], [0, 1]);
  assert.deepEqual(modelNames(addModels({}, totals.get('b').models), pricing), ['Claude Opus 5.5']);
});
