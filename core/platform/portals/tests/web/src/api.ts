/** The answers of the portal's own API (core/platform/portals/tests/README.md), and how its figures are written. */
import type { PortalRecord, RefLink } from '@dashapp/platform-ui';

/** One automated run in short. */
export type Brief = {
  id: string; title: string; project: string; kind: string; status: string; branch: string; commit: string; at: string;
  total: number; failed: number; passRate: number | null; durationMs: number; lineCoverage: number | null;
};

export type SignalId = 'automated' | 'coverage' | 'manual' | 'bugs' | 'stability' | 'regression';
export type Level = 'high' | 'medium' | 'low' | 'unknown';
export type Verdict = {
  score: number | null; level: Level; ready: boolean;
  signals: Array<{ id: SignalId; score: number | null; weight: number; note: string }>;
  blockers: string[];
  project: { id: string; name: string; mainBranch: string };
  runs: Brief[]; coverage: number | null; openBugs: Record<string, number>;
};
export type Verdicts = { items: Verdict[]; more: number; high: number; medium: number };

export type RunChoices = { mainBranch: string; branches: string[]; kinds: string[] };

export type BugLink = { id: string; title: string; status: string; severity: string };
export type TestRow = {
  key: string; name: string; suite: string; file: string; status: string; durationMs: number; message: string; details: string; flaky: boolean;
  bug: BugLink | null;
  /** What the test did, and where the CI keeps its video or screenshots. */
  steps?: TestStep[]; links?: TestLink[];
};
export type TestStep = { name: string; status: string };
export type TestLink = { label: string; url: string };
export type TestPage = { items: TestRow[]; total: number; page: number; pageSize: number };
export type SuiteRow = { suite: string; total: number; failed: number; skipped: number; durationMs: number };
export type RunDetailAnswer = {
  run: PortalRecord; projectName: string | null; metrics: Record<string, number> | null;
  files: Array<{ file: string; lines: number | null; uncovered: number }> | null;
  suites: SuiteRow[]; previous: Brief | null;
  /** What a load test measured: figures over the run, and every address of the API. */
  timelines?: Timeline[] | null; endpoints?: Endpoint[] | null;
};
export type Timeline = { part: string; seconds: number[]; series: Record<string, number[]> };
export type Endpoint = { name: string; count: number; errors: number; p50Ms: number | null; p95Ms: number | null; p99Ms: number | null };
export type SpeedRow = Endpoint & { before: Endpoint | null };
export type SpeedAnswer = { run: Brief | null; before: Brief | null; items: SpeedRow[] };
export type FiguresAnswer = { items: Array<{ id: string; title: string; at: string; status: string; metrics: Record<string, number> }> };

export type Scenario = Omit<TestRow, 'details' | 'flaky'> & {
  kind: string; at: string; runs: number; failed: number; run: string; case: { id: string; title: string } | null; steps: TestStep[]; links: TestLink[];
};
export type ScenarioAnswer = { items: Scenario[]; runs: number; more: boolean; lost: Array<{ test: string; case: { id: string; title: string } }> };

export type AppError = {
  fingerprint: string; title: string; status: string; component: string; release: string; environment: string; total: number; people: number; lastSeenAt: string;
  bug: BugLink | null;
};
export type ScreenRow = { app: string; page: string; kinds: number; total: number; people: number; firstSeenAt: string; lastSeenAt: string; errors: AppError[] };
export type ScreensAnswer = { items: ScreenRow[]; apps: string[] };

export type CodeIssue = { type: string; severity: string; message: string; rule: string; file: string; line: number | null; link: string };
export type CodeReport = {
  id: string; project: string; projectName?: string; tool: string; gate: string; branch: string; commit: string; link: string; at: string;
  bugs: number | null; vulnerabilities: number | null; hotspots: number | null; smells: number | null; duplicationPercent: number | null;
  coveragePercent: number | null; lines: number | null; debtMinutes: number | null; issues: CodeIssue[];
};
/** How many tests and mocks a part of the code has. */
export type InventoryPlace = { name: string; files: number; tests: number; mocks: number };
export type InventoryCount = { branch: string; commit: string; link: string; at: string; places: InventoryPlace[] };
export type InventoryAnswer = { counts: InventoryCount[] };
export type CodeAnswer = { newest: CodeReport[]; history: CodeReport[]; branches: string[] };

export type Front = {
  days: number; runs: { passed: number; failed: number }; openBugs: Record<string, number>; failed: Brief[]; crashed: number; screens: ScreenRow[];
  lateCases: number;
  manual: { open: number; items: Array<{ id: string; name: string; dueDate: string; total: number; left: number; failed: number; projectName: string | null }> };
  code: CodeReport[];
};

/** How a deleted case went: the names of the files that went with it and of those another record holds. */
export type CaseDeleted = { deleted: boolean; reason: string; filesRemoved: string[]; filesKept: string[] };

/** The most files one case holds. */
export const MAX_FILES = 10;

export type BugPlace = { environment: string; count: number; platform: string; release: string; lastSeenAt: string | null };
export type BugPage = {
  bug: PortalRecord;
  error: { name: string; message: string; level: string; app: string; page: string; component: string; release: string; firstSeenAt: string | null; lastSeenAt: string | null } | null;
  stack: string;
  environments: BugPlace[];
  lastDevice: string;
  statusChanges: Array<{ at: string; by: string; from: string | null; to: string | null }>;
};

/** A link that shows a bug to somebody without an account. */
export type BugShare = { id: string; status: string; createdBy: string; createdAt: string; expiresAt: string | null };
/** What such a link shows. */
export type SharedBug = {
  org: { name: string };
  page: {
    title: string; project: string | null; status: string; statusLabel: string; severity: string; severityLabel: string; environment: string; build: string; dueDate: string;
    description: string; steps: string[]; occurrences: number; createdAt: string; updatedAt: string;
  };
};

export type CaseChanges = { items: Array<{ id: string; what: string; by: string; at: string; changes: Array<{ field: string; from: string | null; to: string }> }> };
export type DiffItem = { key: string; name: string; suite: string; message: string; durationMs: number; before: { status: string; durationMs: number } | null };
export type DiffPart = { count: number; items: DiffItem[] };
export type DiffPartId = 'newFailures' | 'stillFailing' | 'fixed' | 'added' | 'removed' | 'slower';
export type Comparison = { head: Brief; base: null } | ({
  head: Brief; base: Brief;
  change: { total: number | null; passRate: number | null; durationMs: number | null; lineCoverage: number | null };
} & Record<DiffPartId, DiffPart>);

export type FlakyRow = {
  key: string; name: string; suite: string; kind: string; message: string;
  runs: number; failed: number; retries: number; mixed: number; flips: number; failureRate: number; lastStatus: string;
  recent: Array<{ run: string; status: string; flaky: boolean }>;
};
export type FlakyAnswer = { runs: number; items: FlakyRow[] };
export type HistoryAnswer = {
  key: string; name: string; suite: string; file: string; bug: BugLink | null;
  results: Array<{ status: string; durationMs: number; message: string; flaky: boolean; at: string; run: Brief }>;
};

export type CiToken = {
  id: string; project: string; name: string; hint: string; status: 'active' | 'revoked' | 'expired';
  createdBy: string; createdAt: string; lastUsedAt: string | null; expiresAt: string | null; revokedAt: string | null; revokedBy: string | null;
};
export type CiTokens = { items: CiToken[]; manages: boolean; address: string; chunkBytes: number };

export type TestsSettings = {
  weights: Record<SignalId, number>; high: number; medium: number; minCoverage: number; autoBugs: boolean; keepDays: number;
  errorBugs: number; codeGate: boolean; columnLimits: Record<string, number>;
};
export type SavedSettings = { settings: TestsSettings; version: number; updatedBy: string | null; updatedAt: string | null };

export type CasePage = {
  case: PortalRecord;
  steps: Array<{ action: string; expected: string }>;
  history: Array<{ id: string; run: RefLink | null; status: string; note: string; by: string; at: string }>;
  bugs: BugLink[];
  automated: { status: string; at: string; message: string } | null;
  comments: Array<{ id: string; body: string; by: string; at: string | null; editedAt: string | null }>;
};

export type StepMark = { action: string; expected: string; status: string; note: string };
export type CaseResult = PortalRecord & { stepList: StepMark[]; bug: BugLink | null };
export type Tally = { name: string; total: number; passed: number; failed: number; blocked: number; skipped: number; left: number; passRate: number | null };
export type ManualRun = {
  run: PortalRecord; results: CaseResult[]; owns?: boolean;
  report: { passRate: number | null; bySuite: Tally[]; byPriority: Tally[]; byPerson: Tally[] };
};

/** The text a record keeps under a key; '' for none. */
export const textOf = (record: PortalRecord, key: string): string => {
  const value = record.values[key];
  return typeof value === 'string' ? value : '';
};
/** The number a record keeps under a key; null for none. */
export const numberOf = (record: PortalRecord, key: string): number | null => {
  const value = record.values[key];
  return typeof value === 'number' ? value : null;
};

/** "84.5%", or a dash. */
export const percent = (value: number | null | undefined): string =>
  value === null || value === undefined ? '—' : `${Math.round(value * 10) / 10}%`;

/** "320 ms", "12.4 s", "3 min 5 s". */
export function duration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return '—';
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${Math.round(ms / 100) / 10} s`;
  const seconds = Math.round(ms / 1000);
  return `${Math.floor(seconds / 60)} min ${seconds % 60} s`;
}

/** "+3", "−2" or "0", written with `write`. */
export const change = (value: number | null | undefined, write: (n: number) => string): string => {
  if (value === null || value === undefined) return '—';
  if (value === 0) return 'No change';
  return `${value > 0 ? '+' : '−'}${write(Math.abs(value))}`;
};

/* ---- End to end and stress tests of the platform team ---- */

/** What a settings page keeps: the values, and the version the next save must name. */
export type Saved<T> = { settings: T; version: number; updatedBy: string; updatedAt: string | null };

export type E2eSettingsData = {
  project: string; repo: string; workflow: string; ref: string; suites: string[]; schedule: boolean; frequency: string; timeOfDay: string; weekday: number;
  muteMessages: boolean; holdOtp: boolean; purgeAfter: boolean; testDomain: string; testPhone: string; safetyMinutes: number;
  alert: boolean; slackChannel: string; slackChannelName: string;
};
export type E2eRuns = {
  items: PortalRecord[]; ready: boolean; safety: PortalRecord | null; suites: string[]; ref: string; project: string;
};
export type SlackChannel = { id: string; name: string; private?: boolean };
export type SlackChannels = { team?: string; channels: SlackChannel[] };

export type StressSettingsData = {
  enabled: boolean; project: string; repo: string; workflow: string; ref: string; allowedHost: string; maxUsers: number; maxDurationSeconds: number; abortErrorPercent: number; stopServerPercent: number;
};
export type StressRuns = {
  items: PortalRecord[]; enabled: boolean; allowedHost: string; maxUsers: number; maxDurationSeconds: number; project: string;
};
/** `serverCpu` and `serverMemory` are how full DashApp's own server was, in percent; null until Tech says so. */
export type StressSample = {
  at: string; users: number; rps: number; requests: number; errors: number; p50Ms: number; p95Ms: number; p99Ms: number; serverCpu: number | null; serverMemory: number | null;
};
export type StressLive = { run: PortalRecord; samples: StressSample[]; live: boolean; now: string };
