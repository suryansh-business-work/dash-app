/** Exit cases: what the HR extension answers (`exits.rs`), the calls of the page and the rules of its forms. */
import { dates, rules, y, type FormOption, type Tone } from '@dashapp/platform-ui';
import { hrPost, hrPut } from '../api.ts';
import type { AccessAnswer } from '../people/access.ts';

export type Exit = {
  id: string; employeeId: string; employee: string; employeeName: string; stage: string; open: boolean; exitType: string; resignedOn: string;
  lastDay: string | null; daysLeft: number | null; reason: string; knowledgeTransferDone: boolean; documentsIssued: boolean; interviewNotes: string;
  settlement: number | null; log: Array<{ stage: string; at: string; by: string; note: string | null }>; version: number;
  /** Equipment they still have, and how far their leaving checklist is. */
  held: Array<{ id: string; title: string }>; checklist: { id: string; done: number; total: number } | null;
} & AccessAnswer;
export type Exits = { exits: Exit[] };

const at = (id: string, more = '') => `exits/${encodeURIComponent(id)}${more}`;
export const startExit = (org: string, body: unknown) => hrPost<Exit>(org, 'exits', body);
export const saveExit = (org: string, e: Exit, body: object) => hrPut<Exit>(org, at(e.id), { ...body, version: e.version });
export const moveExit = (org: string, e: Exit, body: object) => hrPost<Exit>(org, at(e.id, '/stage'), body);

/** The stages in their order; an exit can also be withdrawn. */
export const STAGES: readonly FormOption[] = [
  { value: 'resigned', label: 'Resigned' }, { value: 'approved', label: 'Approved' }, { value: 'notice', label: 'Serving notice' },
  { value: 'clearance', label: 'Clearance' }, { value: 'settlement', label: 'Final settlement' }, { value: 'exited', label: 'Exited' },
];
export const WITHDRAWN = 'withdrawn';
export const stageName = (stage: string) => STAGES.find((s) => s.value === stage)?.label ?? 'Withdrawn';
export const STAGE_TONE: Record<string, Tone> = { resigned: 'warn', approved: 'info', notice: 'info', clearance: 'info', settlement: 'info', exited: 'neutral', withdrawn: 'good' };

/** "Last day in 12 days" of someone who is leaving. */
export function lastDayText(e: Exit): string {
  if (!e.lastDay) return 'No last working day yet';
  if (e.daysLeft === null) return 'Last working day has passed';
  if (e.daysLeft === 0) return 'Today is the last working day';
  return `${e.daysLeft} ${e.daysLeft === 1 ? 'day' : 'days'} left`;
}

const NOTE = 2000;
export const startSchema = y.object({
  employeeId: y.string().required('Choose who wants to leave.'),
  resignedOn: rules.day().required('Enter the day they told you.').test('past', 'This day is still ahead', (day) => !dates.isDay(day) || day <= dates.todayKey()),
  exitType: y.string().required('Choose an exit type.'),
  reason: rules.text(NOTE),
});

/** Moving to a stage: approving needs a last working day, withdrawing a reason. */
export const moveSchema = (stage: string, exit: Exit, hasReports: boolean) => y.object({
  note: stage === WITHDRAWN ? rules.text(NOTE).required('Say why they stay.').min(3) : rules.text(NOTE),
  ...(stage === 'approved' && !exit.lastDay ? {
    exitDate: rules.day().required('Enter the last working day.').test('after', 'The last day is before they resigned', (day) => !dates.isDay(day) || day >= exit.resignedOn),
    eligibleForRehire: y.boolean().required(),
    removeAccess: y.boolean(),
    handOverTo: hasReports ? y.string().required('Choose who their reports go to.') : y.string(),
  } : {}),
});

export const caseSchema = y.object({
  knowledgeTransferDone: y.boolean().required(),
  documentsIssued: y.boolean().required(),
  interviewNotes: rules.text(4000),
  settlement: y.number().nullable().default(null).test('decimals', 'Use at most 2 decimals', (v) => v == null || Math.round(v * 100) / 100 === v),
});
