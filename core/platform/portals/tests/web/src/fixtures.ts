/** Sample answers of the Tests API for the page tests. */
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { record, sessionAs } from '@dashapp/platform-ui/testing';
import type {
  AppError, Brief, CasePage, CaseResult, CiTokens, CodeReport, Comparison, DiffPart, FlakyRow, Front, HistoryAnswer, ManualRun, RunDetailAnswer, E2eRuns, E2eSettingsData, Saved, SavedSettings, ScreenRow, StressLive, StressRuns, StressSettingsData, TestPage, TestRow, Verdict,
} from './api.ts';
import portal from '../../portal.json';

export const definition = portal as unknown as PortalDefinition;
export const member = sessionAs('tests', 'member');
export const owner = sessionAs('tests', 'owner');
export const API = '/api/o/acme';
export const M = (module: string) => `${API}/m/${module}`;
export const page = (items: PortalRecord[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

export const shop = record({ name: 'Shop', defaultBranch: 'main' }, { id: 'p1' });
export const site = record({ name: 'Website', defaultBranch: 'main' }, { id: 'p2' });
export const PROJECTS = { [`GET ${M('projects')}`]: page([shop, site]) };
export const STAFF = { [`GET ${API}/staff`]: { items: [{ email: 'ravi@acme.com', name: 'Ravi', role: 'member' }] } };

export const brief = (over: Partial<Brief> = {}): Brief => ({
  id: 'r1', title: 'Unit tests on main', project: 'p1', kind: 'unit', status: 'passed', branch: 'main', commit: 'abcdef1234567', at: '2026-12-10T10:00:00Z',
  total: 10, failed: 0, passRate: 100, durationMs: 12_400, lineCoverage: 81.5, ...over,
});

export const verdict = (over: Partial<Verdict> = {}): Verdict => ({
  score: 91.4, level: 'high', ready: true, blockers: [],
  signals: [
    { id: 'automated', score: 100, weight: 35, note: '1 passing run of 1 kind on the main branch.' },
    { id: 'manual', score: null, weight: 15, note: 'No manual run has results yet.' },
  ],
  project: { id: 'p1', name: 'Shop', mainBranch: 'main' }, runs: [brief()], coverage: 81.5, openBugs: { high: 2 }, ...over,
});

export const appError = (over: Partial<AppError> = {}): AppError => ({
  fingerprint: 'f1', title: 'Cannot read total', status: 'open', component: 'Cart', release: '5.0.1', environment: 'production', total: 9, people: 3, lastSeenAt: '2026-12-10T10:00:00Z', bug: null, ...over,
});
export const screenRow = (over: Partial<ScreenRow> = {}): ScreenRow => ({
  app: 'shop-web', page: '/checkout', kinds: 1, total: 9, people: 3, firstSeenAt: '2026-12-09T10:00:00Z', lastSeenAt: '2026-12-10T10:00:00Z', errors: [appError()], ...over,
});
export const codeReport = (over: Partial<CodeReport> = {}): CodeReport => ({
  id: 'q1', project: 'p1', projectName: 'Shop', tool: 'SonarQube', gate: 'failed', branch: 'main', commit: 'abcdef1234567', link: 'https://ci.example.com/scan/1', at: '2026-12-10T10:00:00Z',
  bugs: 2, vulnerabilities: 1, hotspots: 0, smells: 40, duplicationPercent: 1.2, coveragePercent: 88, lines: 5000, debtMinutes: 4, issues: [], ...over,
});
export const front = (over: Partial<Front> = {}): Front => ({
  days: 14, runs: { passed: 8, failed: 1 }, openBugs: { critical: 1, high: 2, low: 4 }, failed: [], crashed: 1, lateCases: 0, screens: [screenRow()], manual: { open: 0, items: [] }, code: [], ...over,
});

export const choices = { mainBranch: 'main', branches: ['main', 'feature'], kinds: ['unit', 'e2e'] };

export const row = (over: Partial<TestRow> = {}): TestRow => ({
  key: 'k1', name: 'adds the tax', suite: 'cart', file: 'cart.test.ts', status: 'passed', durationMs: 12, message: '', details: '', flaky: false, bug: null, ...over,
});
export const bug = { id: 'b1', title: 'Tax is wrong', status: 'open', severity: 'high' };
export const failing = row({ key: 'k2', name: 'empties the cart', status: 'failed', message: 'expected 0, got 1', details: 'at cart.test.ts:21' });
export const tests = (items: TestRow[], over: Partial<TestPage> = {}): TestPage => ({ items, total: items.length, page: 1, pageSize: 50, ...over });

export const runRecord = record({
  title: 'Unit tests on main', project: 'p1', kind: 'unit', status: 'failed', branch: 'main', commit: 'abcdef1234567', runKey: '77', link: 'https://ci.example.com/77',
  total: 10, passed: 8, failed: 1, skipped: 1, flaky: 0, passRate: 88.89, durationMs: 185_000, lineCoverage: 81.5, startedAt: '2026-12-10T09:58:00Z',
}, { id: 'r1' });
export const runDetail = (over: Partial<RunDetailAnswer> = {}): RunDetailAnswer => ({
  run: runRecord, projectName: 'Shop', metrics: { p95Ms: 320 }, files: [{ file: 'src/cart.ts', lines: 40, uncovered: 12 }],
  suites: [{ suite: 'cart', total: 8, failed: 1, skipped: 0, durationMs: 900 }, { suite: '', total: 2, failed: 0, skipped: 1, durationMs: 5 }],
  previous: brief({ id: 'r0', passRate: 100 }), ...over,
});

const none: DiffPart = { count: 0, items: [] };
const part = (name: string, more: object = {}, count = 1): DiffPart => ({
  count, items: [{ key: name, name, suite: 'cart', message: '', durationMs: 4000, before: null, ...more }],
});
export const comparison: Comparison = {
  head: brief(), base: brief({ id: 'r0', title: 'Unit tests on main, before' }),
  change: { total: 2, passRate: -11.1, durationMs: 0, lineCoverage: null },
  newFailures: part('empties the cart', { message: 'expected 0, got 1' }, 3), stillFailing: none, fixed: part('shows the total'), added: none, removed: none,
  slower: part('loads the list', { before: { status: 'passed', durationMs: 1000 } }),
};
export const same: Comparison = { ...comparison, newFailures: none, fixed: none, slower: none } as Comparison;

export const flaky: FlakyRow = {
  key: 'k3', name: 'opens the menu', suite: 'nav', kind: 'e2e', message: '', runs: 12, failed: 3, retries: 1, mixed: 2, flips: 4, failureRate: 25, lastStatus: 'passed',
  recent: [{ run: 'a', status: 'failed', flaky: false }, { run: 'b', status: 'passed', flaky: true }, { run: 'c', status: 'skipped', flaky: false }],
};
export const history: HistoryAnswer = {
  key: 'k3', name: 'opens the menu', suite: 'nav', file: 'nav.spec.ts', bug,
  results: [
    { status: 'failed', durationMs: 30, message: 'no menu', flaky: false, at: '2026-12-10T10:00:00Z', run: brief() },
    { status: 'passed', durationMs: 20, message: '', flaky: true, at: '2026-12-09T10:00:00Z', run: brief({ id: 'r0', title: 'Older run' }) },
  ],
};

export const tokens = (over: Partial<CiTokens> = {}): CiTokens => ({
  items: [
    { id: 't1', project: 'p1', name: 'GitHub Actions', hint: 'dtt_t1_…9f3a', status: 'active', createdBy: 'asha@acme.com', createdAt: '2026-12-01T10:00:00Z', lastUsedAt: '2026-12-10T10:00:00Z', expiresAt: null, revokedAt: null, revokedBy: null },
    { id: 't2', project: 'p1', name: 'Old CI', hint: 'dtt_t2_…77aa', status: 'revoked', createdBy: 'asha@acme.com', createdAt: '2026-11-01T10:00:00Z', lastUsedAt: null, expiresAt: '2027-01-01T10:00:00Z', revokedAt: '2026-11-20T10:00:00Z', revokedBy: 'asha@acme.com' },
  ],
  manages: true, address: 'https://tests.dashapp.cloud/api/ci', chunkBytes: 250_000, ...over,
});

export const settings: SavedSettings = {
  settings: {
    weights: { automated: 35, coverage: 15, manual: 15, bugs: 20, stability: 5, regression: 10 }, high: 85, medium: 60, minCoverage: 0, autoBugs: false, keepDays: 90,
    errorBugs: 5, codeGate: true, columnLimits: {},
  },
  version: 3, updatedBy: 'asha@acme.com', updatedAt: '2026-12-01T10:00:00Z',
};

export const caseRecord = record({
  title: 'Pay with a card', project: 'p1', suite: 's1', caseType: 'smoke', priority: 'high', stage: 'ready', preconditions: 'A cart with one item',
  steps: 'Press Pay => The receipt opens\nClose it', assignee: 'ravi@acme.com', tags: ['checkout'], dueDate: '2020-01-31', area: 'website', environment: 'staging', estimateMinutes: 5, reference: 'https://tickets.example.com/9',
  automatedBy: 'pays with a card', attachments: [{ id: 'f1', name: 'cart.png', mime: 'image/png', size: 10 }], retired: true,
}, { id: 'c1', version: 4, refs: { project: { id: 'p1', title: 'Shop', deleted: false }, suite: { id: 's1', title: 'Checkout', deleted: false } } });
export const casePage = (over: Partial<CasePage> = {}): CasePage => ({
  case: caseRecord,
  steps: [{ action: 'Press Pay', expected: 'The receipt opens' }, { action: 'Close it', expected: '' }],
  history: [
    { id: 'x1', run: { id: 'm1', title: 'Release 5', deleted: false }, status: 'failed', note: 'No receipt', by: 'ravi@acme.com', at: '2026-12-10T10:00:00Z' },
    { id: 'x2', run: { id: 'm2', title: null, deleted: true }, status: 'untested', note: '', by: '', at: '' },
    { id: 'x3', run: null, status: 'passed', note: '', by: '', at: '' },
  ],
  bugs: [bug], automated: { status: 'passed', at: '2026-12-10T10:00:00Z', message: '' },
  comments: [
    { id: 'n1', body: 'Try with a saved card too', by: 'asha@acme.com', at: '2026-12-10T10:00:00Z', editedAt: null },
    { id: 'n2', body: 'Agreed', by: 'ravi@acme.com', at: null, editedAt: '2026-12-11T10:00:00Z' },
  ],
  ...over,
});

export const result = (id: string, values: Record<string, unknown>, over: Partial<CaseResult> = {}): CaseResult => ({
  ...record({ title: `Case ${id}`, suite: 'Checkout', priority: 'high', status: 'untested', ...values }, { id, version: 2 }), stepList: [], bug: null, ...over,
});
export const manualRun = (over: Partial<ManualRun> = {}, values: Record<string, unknown> = {}): ManualRun => ({
  run: record({
    name: 'Release 5', project: 'p1', plan: 'pl1', status: 'open', environment: 'staging', build: '5.0.1', dueDate: '2026-12-20', total: 3, passed: 1, failed: 1, blocked: 0, skipped: 0, left: 1,
    notes: 'Before Friday', ...values,
  }, { id: 'm1', version: 6, refs: { project: { id: 'p1', title: 'Shop', deleted: false }, plan: { id: 'pl1', title: 'Smoke', deleted: false } } }),
  results: [
    result('x1', { assignee: 'asha@acme.com', preconditions: 'Sign in' }, {
      stepList: [{ action: 'Press Pay', expected: 'The receipt opens', status: '', note: '' }, { action: 'Close it', expected: '', status: '', note: '' }],
    }),
    result('x2', { status: 'failed', note: 'Broken', executedBy: 'ravi@acme.com', executedAt: '2026-12-10T10:00:00Z' }),
    result('x3', { status: 'passed', assignee: 'ravi@acme.com', executedAt: '2026-12-10T10:00:00Z' }, { bug }),
  ],
  owns: true,
  report: {
    passRate: 50,
    bySuite: [{ name: 'Checkout', total: 3, passed: 1, failed: 1, blocked: 0, skipped: 0, left: 1, passRate: 50 }],
    byPriority: [{ name: 'high', total: 3, passed: 1, failed: 1, blocked: 0, skipped: 0, left: 1, passRate: 50 }],
    byPerson: [{ name: 'Not run', total: 1, passed: 0, failed: 0, blocked: 0, skipped: 0, left: 1, passRate: null }],
  },
  ...over,
});

/* ---- End to end and stress tests ---- */

export const e2eRun = (values: Record<string, unknown> = {}, id = 'e1') => record({
  title: 'End to end on main', project: 'p1', status: 'passed', trigger: 'manual', ref: 'main', suites: ['checkout'], startedBy: 'root@dashapp.cloud', message: '', ...values,
}, { id });
export const safety = (values: Record<string, unknown> = {}) => record({ scope: 'org', active: true, until: '2026-12-10T12:00:00Z', reason: 'An end to end run is on.', ...values }, { id: 's1' });
export const e2eRuns = (over: Partial<E2eRuns> = {}): E2eRuns => ({ items: [e2eRun()], ready: true, safety: null, suites: ['checkout'], ref: 'main', project: 'p1', ...over });

export const e2eSettings: Saved<E2eSettingsData> = {
  settings: {
    project: 'p1', repo: 'acme/web', workflow: 'e2e.yml', ref: 'main', suites: ['checkout'], schedule: false, frequency: 'daily', timeOfDay: '02:00', weekday: 1,
    muteMessages: true, holdOtp: true, purgeAfter: false, testDomain: 'test.example.com', testPhone: '', safetyMinutes: 90, alert: true, slackChannel: 'C01BUILDS', slackChannelName: 'builds',
  },
  version: 1, updatedBy: 'root@dashapp.cloud', updatedAt: '2026-12-01T10:00:00Z',
};

export const stressRun = (values: Record<string, unknown> = {}, id = 's1') => record({
  title: 'Stress load · 20 users', project: 'p1', scenario: 'load', users: 20, status: 'running', startedBy: 'root@dashapp.cloud', target: 'https://api.staging.example.com/health',
  requests: 500, errors: 5, errorRate: 1, rps: 80.5, p50Ms: 40, p95Ms: 220, p99Ms: 400, peakUsers: 20, message: '', ...values,
}, { id });
export const stressRuns = (over: Partial<StressRuns> = {}): StressRuns => ({
  items: [stressRun()], enabled: true, allowedHost: 'staging.example.com', maxUsers: 50, maxDurationSeconds: 120, project: 'p1', ...over,
});
export const stressLive = (over: Partial<StressLive> = {}): StressLive => ({
  run: stressRun(), live: true, now: '2026-12-10T10:00:10Z',
  samples: [
    { at: '2026-12-10T10:00:00Z', users: 5, rps: 60, requests: 100, errors: 1, p50Ms: 30, p95Ms: 200, p99Ms: 300, serverCpu: 41, serverMemory: 62.5 },
    { at: '2026-12-10T10:00:05Z', users: 20, rps: 80.5, requests: 400, errors: 4, p50Ms: 40, p95Ms: 220, p99Ms: 400, serverCpu: null, serverMemory: null },
  ], ...over,
});
export const stressSettings: Saved<StressSettingsData> = {
  settings: { enabled: true, project: 'p1', repo: 'acme/web', workflow: 'stress.yml', ref: 'main', allowedHost: 'staging.example.com', maxUsers: 50, maxDurationSeconds: 120, abortErrorPercent: 40, stopServerPercent: 90 },
  version: 2, updatedBy: 'root@dashapp.cloud', updatedAt: '2026-12-01T10:00:00Z',
};
