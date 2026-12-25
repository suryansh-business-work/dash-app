/** What the forms check before they send: the server's own limits. */
import { recordSchema, rules, y, type Field, type FileValue } from '@dashapp/platform-ui';
import type { SignalId } from './api.ts';

const { day, text, whole } = rules;
const long = () => text(10_000);

export const bugSchema = y.object({ title: text(180), severity: text(), assignee: text(), description: long() });

export const runSchema = y.object({ name: text().required('Give the run a name.'), environment: text(), build: text(), dueDate: day(), notes: long() });

/** A new run: every case of its project, those of a plan, or chosen ones. */
export const newRunSchema = runSchema.shape({
  project: text().required('Choose a project.'),
  assignee: text(),
  what: text(),
  plan: text().when('what', { is: 'plan', then: (plan) => plan.required('Choose a plan.') }),
  cases: y.array(y.object({ id: text() })).default([]).when('what', { is: 'cases', then: (cases) => cases.min(1, 'Choose at least one case.') }),
});

export const assignSchema = y.object({ assignee: text() });
/** Why a case is deleted: kept with the deletion and told to Uploads. */
export const deleteCaseSchema = y.object({ reason: y.string().trim().min(3, 'Say why in a few words.').max(500, 'Use at most 500 characters.').required('Say why in a few words.') });
export const commentSchema = y.object({ body: text(2000).required('Write the comment first.') });

export const shareSchema = y.object({ expiresInDays: y.number().nullable().default(null) });

const NAME = 'Say what it is for, in at most 80 characters.';
export const tokenSchema = y.object({ name: y.string().trim().max(80, NAME).required(NAME), expiresInDays: y.number().nullable().default(null) });

/** A test case; its steps are rows here, and one text in the module. */
export const caseSchema = (fields: readonly Field[]) => recordSchema(fields).shape({
  steps: y.array(y.object({
    action: text().when('expected', { is: Boolean, then: (action) => action.required('Say what to do.') }),
    expected: text(),
  })).max(100).default([]),
});

const BAD = ['failed', 'blocked'];
type Marks = ReadonlyArray<{ status: string; note?: string }>;

/** The result the steps add up to, as the server works it out. */
export function resultOf(marks: Marks): string {
  const has = (status: string) => marks.some((m) => m.status === status);
  if (has('failed')) return 'failed';
  if (has('blocked')) return 'blocked';
  if (!marks.some((m) => m.status)) return 'untested';
  if (has('')) return 'in-progress';
  return has('passed') ? 'passed' : 'skipped';
}

/** What happened when a case was run; without a `status` the steps decide. */
export const executeSchema = y.object({
  marks: y.array(y.object({ status: text(), note: text(300) })).default([]),
  status: text().test('steps', 'A step failed or is blocked, so the case did not pass.', (status, { parent }) => status !== 'passed' || !(parent.marks as Marks).some((m) => BAD.includes(m.status))),
  note: long().test('said', 'Say what went wrong, here or on the step.', (note, { parent }) => {
    const marks = parent.marks as Marks;
    return Boolean(note) || !BAD.includes(parent.status || resultOf(marks)) || marks.some((m) => BAD.includes(m.status) && m.note);
  }),
  evidence: y.array(y.mixed<FileValue>().defined()).default([]),
});

const flag = y.boolean().default(false);
const weight = () => whole(0, 100, 'Use weights from 0 to 100.');
const SCORE = 'High must be above medium, and both between 1 and 100.';
const DAYS = 'Keep runs for 7 to 3650 days, or 0 for ever.';
const weights: Record<SignalId, ReturnType<typeof weight>> = { automated: weight(), coverage: weight(), manual: weight(), bugs: weight(), stability: weight(), regression: weight() };

/** `stages` are the columns of the board, each with a limit of its own. */
export const settingsSchema = (stages: readonly string[]) => y.object({
  weights: y.object(weights).test('sum', 'Give at least one signal a weight.', (all) => Object.values(all).some((n) => n !== 0)),
  high: whole(1, 100, SCORE).test('above', SCORE, (high, { parent }) => !(parent.medium >= high)),
  medium: whole(1, 100, SCORE),
  minCoverage: whole(0, 100, 'Use a percentage from 0 to 100.'),
  errorBugs: whole(0, 1_000_000, 'Use a number up to 1,000,000, or 0.'),
  keepDays: whole(0, 3650, DAYS).test('week', DAYS, (days) => days === 0 || days >= 7),
  autoBugs: flag,
  codeGate: flag,
  columnLimits: y.object(Object.fromEntries(stages.map((stage) => [stage, whole(0, 1000, 'A column holds 1 to 1000 cards, or 0 for no limit.')]))),
});

/* ---- End to end and stress tests ---- */

const FILE = /^[A-Za-z0-9._-]+$/;
const REF = /^[A-Za-z0-9._/-]+$/;
const REPO = /^[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+$/;
const HOST = /^([A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?\.)+[A-Za-z]{2,}$/;
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;
const PHONE = /^\+?\d{8,15}$/;

const repo = () => text(100).matches(REPO, { message: 'Write the repository like owner/name.', excludeEmptyString: true });
const workflow = () => text(100).matches(FILE, { message: "Write the workflow's file name, like e2e.yml.", excludeEmptyString: true });
const branch = () => text(200).required('Write a branch or tag, like main.').matches(REF, 'Write a branch or tag, like main.').test('dots', 'Write a branch or tag, like main.', (v) => !v.includes('..'));

/** A line of comma-separated suites, as the form holds them. */
export const suiteList = (line: string): string[] => line.split(',').map((s) => s.trim()).filter(Boolean);
const suites = () => text(2000).test('suites', 'Use up to 50 suites, each at most 100 characters.', (v) => {
  const list = suiteList(v);
  return list.length <= 50 && list.every((s) => s.length <= 100);
});

/** Start an end to end run; what is left empty comes from the settings. */
export const e2eStartSchema = y.object({
  ref: text(200).matches(REF, { message: 'Write a branch or tag, like main.', excludeEmptyString: true }),
  suites: suites(),
});

export const e2eSettingsSchema = y.object({
  project: text(),
  repo: repo(),
  workflow: workflow(),
  ref: branch(),
  suites: suites(),
  schedule: flag,
  frequency: text().oneOf(['daily', 'weekly'], 'Choose daily or weekly.'),
  timeOfDay: text().matches(TIME, 'Write the time like 02:30.'),
  weekday: whole(0, 6, 'Choose a day of the week.'),
  muteMessages: flag,
  holdOtp: flag,
  purgeAfter: flag,
  testDomain: text(253).matches(HOST, { message: 'Write the domain only, like example.com.', excludeEmptyString: true }),
  testPhone: text(20).matches(PHONE, { message: 'Write the number with its country code, like +15550100.', excludeEmptyString: true }),
  safetyMinutes: whole(10, 720, 'Use 10 to 720 minutes.'),
  alert: flag,
  slackChannel: text(30),
  slackChannelName: text(80),
}).test('schedule', 'Choose the project, repository and workflow before it runs by itself.', function check(v) {
  return !v.schedule || Boolean(v.project && v.repo && v.workflow) || this.createError({ path: 'schedule', message: 'Choose the project, repository and workflow before it runs by itself.' });
}).test('purge', 'Say which test accounts to clear: their domain or phone number.', function check(v) {
  return !v.purgeAfter || Boolean(v.testDomain || v.testPhone) || this.createError({ path: 'purgeAfter', message: 'Say which test accounts to clear: their domain or phone number.' });
}).test('channel', 'Choose the channel to tell.', function check(v) {
  return !v.alert || Boolean(v.slackChannel) || this.createError({ path: 'slackChannel', message: 'Choose the channel to tell.' });
});

/** A stress test within the limits the settings give. */
export const stressStartSchema = (maxUsers: number, maxSeconds: number, host: string) => y.object({
  scenario: text(40).required('Choose a scenario.'),
  users: whole(1, maxUsers, `Use 1 to ${maxUsers} users.`),
  durationSeconds: whole(10, maxSeconds, `Use 10 to ${maxSeconds} seconds.`),
  rampSeconds: whole(0, maxSeconds, 'The ramp cannot be longer than the run.'),
  target: text(2000).required(`Write an https address on ${host}.`).test('host', `Only https addresses on ${host} can be loaded.`, (v) => {
    try {
      const url = new URL(v);
      return url.protocol === 'https:' && !url.username && (!url.port || url.port === '443') && (url.hostname === host || url.hostname.endsWith(`.${host}`));
    } catch {
      return false;
    }
  }),
}).test('ramp', 'The ramp cannot be longer than the run.', function check(v) {
  return v.rampSeconds <= v.durationSeconds || this.createError({ path: 'rampSeconds', message: 'The ramp cannot be longer than the run.' });
});

export const stressSettingsSchema = y.object({
  enabled: flag,
  project: text(),
  repo: repo(),
  workflow: workflow(),
  ref: branch(),
  allowedHost: text(253).matches(HOST, { message: 'Write a staging host only, like staging.example.com.', excludeEmptyString: true })
    .test('staging', 'Write a staging host only, like staging.example.com: one with a label called staging.', (v) => !v || v.split('.').includes('staging')),
  maxUsers: whole(1, 100_000, 'Use 1 to 100,000 users.'),
  maxDurationSeconds: whole(10, 7200, 'Use 10 to 7,200 seconds.'),
  abortErrorPercent: whole(0, 100, 'Use a percentage from 0 to 100.'),
  stopServerPercent: whole(0, 100, 'Use a percentage from 0 to 100.'),
}).test('ready', 'Choose the project, repository, workflow and staging host before switching it on.', function check(v) {
  return !v.enabled || Boolean(v.project && v.repo && v.workflow && v.allowedHost) || this.createError({ path: 'enabled', message: 'Choose the project, repository, workflow and staging host before switching it on.' });
});
