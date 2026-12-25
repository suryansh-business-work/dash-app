/**
 * The API of goals, reviews, trainings, attendance, checklists, announcements, requests, a manager's team and handing
 * over approvals (`/api/o/:org/me/...`), and the shapes it answers with.
 */
import { moduleApi, recordApi, request, type PortalRecord } from '@dashapp/platform-ui';
import { mePath, teamPath } from './api.ts';

export type Person = { name: string | null; email: string; jobTitle: string | null };
export type News = { id: string; title: string; body: string; date: string | null; author: string | null; pinned: boolean; audience: string | null; category?: string | null; until?: string };

export type AttendanceMonth = {
  month: string;
  today: string;
  marks: PortalRecord[];
  /** Today's mark, whoever made it. */
  now: PortalRecord | null;
  leave: Array<{ from: string; to: string; halfDay: string | null; leaveType: string | null }>;
  holidays: Array<{ date: string; name: string; optional: boolean }>;
  weeklyOffs: number[];
  choices: Array<{ value: string; label: string }>;
};

export type Step = { key: string; label: string; owner: string; due: string; done: boolean; by: string | null; at: string | null; note: string | null };
export type Checklist = {
  id: string; title: string; purpose: string; employeeName: string | null; baseDate: string | null; status: string; done: number; total: number; late: number; steps: Step[];
};
/** A step that a manager does for someone of the team. */
export type TeamStep = { checklist: string; title: string; employeeName: string | null; key: string; label: string; due: string; late: boolean };
export type ChecklistPage = {
  today: string;
  items: Checklist[];
  team: TeamStep[];
  /** Set while the person serves notice. */
  leaving: { lastDay: string; daysLeft: number } | null;
  /** Equipment to give back. */
  held: string[];
  /** How far my exit is; null when I do not leave. */
  exit: { stage: string; resignedOn: string | null; lastDay: string | null } | null;
};

export type Member = Person & { direct: boolean; onLeave: boolean; attendance: string | null; status: string | null };
export type TeamOverview = {
  today: string;
  members: Member[];
  goals: PortalRecord[];
  trainings: PortalRecord[];
  reviews: PortalRecord[];
  standsInFor: string[];
  waiting: { leave: PortalRecord[]; requests: PortalRecord[]; expenses: PortalRecord[]; reviews: PortalRecord[]; steps: TeamStep[] };
  /** Where the off-computer time of the team is answered; null without the Time Tracker. */
  timeApprovals: string | null;
};
export type HandOver = PortalRecord & { state: 'planned' | 'running' | 'over' };
export type HandOvers = { items: HandOver[]; colleagues: Person[]; standsInFor: string[]; reports: number; today: string };

/** What everyone here sees of someone besides their job; HR and the person write it. */
export type Shown = {
  team?: string; bio?: string; links?: Array<{ label: string; url: string }>; workFrom?: string; country?: string; region?: string; city?: string;
  /** Which photo it is; null without one. */
  photo: string | null;
};
export type Colleague = Shown & { name: string | null; email: string; jobTitle: string | null; department: string | null; location: string | null; manager: string | null };
export type Directory = { departments: string[]; teams: string[]; items: Colleague[] };
/** How I work, as HR has it; what HR left open is the company's. */
export type Work = Shown & {
  position?: string; grade?: string; shift?: string; shiftStarts?: string | null; shiftEnds?: string | null; workTime?: string; workNote?: string;
  hoursPerDay?: number | null; workDays?: string[];
};
export type NoticeWay = { kind: string; label: string; bell: boolean; email: boolean; canEmail: boolean; fixed: boolean };

type Answer = { decision: 'approved' | 'declined'; note: string };
const post = <T = unknown>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });
const at = encodeURIComponent;

export const newsPath = (org: string) => `${mePath(org)}/announcements`;
export const attendancePath = (org: string, month: string) => `${mePath(org)}/attendance?month=${at(month)}`;
export const checklistsPath = (org: string) => `${mePath(org)}/checklists`;
export const teamOverviewPath = (org: string) => `${teamPath(org)}/overview`;
export const handOversPath = (org: string) => `${mePath(org)}/delegations`;

export const reportGoal = (org: string, id: string, body: { progress?: number; note: string; done: boolean }) => post(`${mePath(org)}/goals/${at(id)}/progress`, body);
export const sendSelfAssessment = (org: string, id: string, assessment: string) => post(`${mePath(org)}/reviews/${at(id)}/self`, { assessment });
export const reportTraining = (org: string, id: string, body: { status: string; certificate: string; note: string }) => post(`${mePath(org)}/trainings/${at(id)}/status`, body);
export const markToday = (org: string, body: { status: string; note: string }) => post(`${mePath(org)}/attendance`, body);
export const tickStep = (org: string, id: string, key: string, done: boolean) => post<ChecklistPage>(`${checklistsPath(org)}/${at(id)}/steps/${at(key)}`, { done });
export const withdrawRequest = (org: string, id: string) => post(`${mePath(org)}/requests/${at(id)}/withdraw`);
export const decideRequest = (org: string, id: string, body: Answer) => post(`${teamPath(org)}/requests/${at(id)}/decision`, body);
export const decideExpense = (org: string, id: string, body: Answer) => post(`${teamPath(org)}/expenses/${at(id)}/decision`, body);
/** The uploaded bill of a claim, for the manager who answers it. */
export const teamBillPath = (org: string, id: string) => `${teamPath(org)}/expenses/${at(id)}/bill`;
export const noteGoal = (org: string, id: string, note: string) => post(`${teamPath(org)}/goals/${at(id)}/note`, { note });
export const finishReview = (org: string, id: string, body: object) => post(`${teamPath(org)}/reviews/${at(id)}`, body);
export const handOver = (org: string, body: { toEmail: string; startDate: string; endDate: string; note: string }) => post(handOversPath(org), body);
export const endHandOver = (org: string, id: string) => post(`${handOversPath(org)}/${at(id)}/end`);

export const directoryPath = (org: string) => `${mePath(org)}/directory`;
/** Where a photo is; another version is another address, so a new photo shows at once. */
export const photoUrl = (org: string, email: string, version: string | null) =>
  version === null ? undefined : `${mePath(org)}/people/${at(email)}/photo?v=${at(version)}`;
export const saveAbout = (org: string, body: object) => request<{ work: Work }>(`${mePath(org)}/about`, { method: 'PUT', body });
export const noticeWaysPath = (org: string) => `${mePath(org)}/notices/settings`;
export const saveNoticeWays = (org: string, ways: Record<string, { bell: boolean; email: boolean }>) =>
  request<{ items: NoticeWay[] }>(noticeWaysPath(org), { method: 'PUT', body: { ways } });

/** A new request, or a change of one that nobody handles yet. */
export const saveRequest = (org: string, old: PortalRecord | null, values: Record<string, unknown>) =>
  old
    ? request(recordApi(org, 'requests', old.id), { method: 'PUT', body: { values: { ...old.values, ...values }, version: old.version } })
    : post(moduleApi(org, 'requests'), { values });
