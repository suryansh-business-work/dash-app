/** The Employee portal's own API (`/api/o/:org/me/...`) and the shapes it answers with. */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';
import type { Work } from './people.ts';

/** One leave type's figures for a leave year, as HR worked them out. `available` is null for unpaid types. */
export type Balance = {
  code: string;
  name: string;
  paid: boolean;
  granted: number;
  carried: number;
  adjusted: number;
  taken: number;
  pending: number;
  available: number | null;
  closing: number;
};
export type LeaveBalances = { year: number; from: string; to: string; balances: Balance[] };
export type WorkRules = { weeklyOffs: number[]; leaveYearStartMonth: number; backdateDays: number };

export type Me = {
  profile: PortalRecord | null;
  managerName: string | null;
  balances: LeaveBalances | null;
  rules: WorkRules;
  leaveTypes: PortalRecord[];
  work: Work;
  reports: number;
};

export type Preview = {
  days: number;
  dates: Array<[string, number]>;
  holidays: Array<{ date: string; name: string }>;
  /** Days left of this type before and after the request; null when HR keeps no count for it. */
  available: number | null;
  after: number | null;
  /** Why asking for these dates would be refused. */
  problem: string | null;
};
export type Team = { members: Array<{ name: string | null; email: string | null; jobTitle: string | null }>; leave: PortalRecord[] };
export type CalendarLeave = {
  id: string;
  from: string;
  to: string;
  name: string;
  email: string;
  status: string;
  leaveType: string | null;
  halfDay: string | null;
  mine: boolean;
};
/** A day a salary comes: paid, dated by a released payslip, or expected from HR's pay calendar. */
export type PayDay = { date: string; month: string; status: 'paid' | 'scheduled' | 'expected' };
/** A target without a report yet, and the day it is due. */
export type DueTarget = { id: string; title: string; date: string; late: boolean };
export type PayStructures = { current: PortalRecord | null; next: PortalRecord | null; past: PortalRecord[] };
export type MonthView = {
  month: string;
  today: string;
  payDays: PayDay[];
  targets: DueTarget[];
  weeklyOffs: number[];
  holidays: Array<{ date: string; name: string; optional: boolean }>;
  leave: CalendarLeave[];
};

export type LeaveInput = { summary: string; leaveType: string; startDate: string; endDate: string; halfDay: string | null; handover: string };
export type ContactInput = {
  phone: string;
  personalEmail: string;
  address: string;
  permanentAddress: string;
  emergencyName: string;
  emergencyRelation: string;
  emergencyPhone: string;
};
export type Achievement = { title: string; details: string };
export type TargetReport = { selfPercent: number; achievedValue: number | null; selfComment: string; achievements: Achievement[] };
export type BankInput = {
  accountName: string;
  accountNumber: string;
  confirmNumber: string;
  ifsc: string;
  bankName: string;
  reason: string;
  proof: { id: string; name: string; mime: string; size: number };
};

export type Notices = { items: PortalRecord[]; unread: number };
export type Home = {
  profile: PortalRecord | null;
  balances: LeaveBalances | null;
  unread: number;
  notices: PortalRecord[];
  targets: PortalRecord[];
  /** Targets to report on around now, late ones first; empty when HR switched reminders off. */
  targetsDue: DueTarget[];
  payslip: PortalRecord | null;
  upcoming: PortalRecord[];
  teamWaiting: number;
  /** Everything that waits for a manager's answer: leave, requests, reviews and checklist steps. */
  approvals: number;
  news: Array<{ id: string; title: string; date: string | null }>;
  /** Trainings, reviews, checklist steps, policies to accept and papers to sign, the ones due first on top. */
  toDo: Array<{ kind: 'training' | 'review' | 'step' | 'policy' | 'paper'; id: string; title: string; date: string | null; late: boolean }>;
  nextHoliday: { date: string; name: string; optional: boolean } | null;
  claims: { submitted: number; approved: number };
};

export const mePath = (org: string) => `${orgApi(org)}/me`;
export const homePath = (org: string) => `${mePath(org)}/home`;
export const noticesPath = (org: string) => `${mePath(org)}/notices`;
export const teamPath = (org: string) => `${mePath(org)}/team`;
export const calendarPath = (org: string, month: string) => `${mePath(org)}/calendar?month=${encodeURIComponent(month)}`;

export const previewLeave = (org: string, body: Omit<LeaveInput, 'summary' | 'handover'>) =>
  request<Preview>(`${mePath(org)}/leave/preview`, { method: 'POST', body });
export const applyLeave = (org: string, body: LeaveInput) =>
  request<{ request: PortalRecord }>(`${mePath(org)}/leave`, { method: 'POST', body });
export const cancelLeave = (org: string, id: string) =>
  request<{ request: PortalRecord }>(`${mePath(org)}/leave/${encodeURIComponent(id)}/cancel`, { method: 'POST' });
export const decideTeamLeave = (org: string, id: string, body: { decision: 'approved' | 'declined'; note: string }) =>
  request<{ request: PortalRecord }>(`${teamPath(org)}/leave/${encodeURIComponent(id)}/decision`, { method: 'POST', body });
/** Marks one notice as read, or all of them. */
export const readNotices = (org: string, id?: string) =>
  request<{ unread: number }>(`${noticesPath(org)}/${id ? `${encodeURIComponent(id)}/` : ''}read`, { method: 'POST' });
export const withdrawClaim = (org: string, id: string) =>
  request<{ claim: PortalRecord }>(`${mePath(org)}/expense-claims/${encodeURIComponent(id)}/withdraw`, { method: 'POST' });
export const withdrawBankChange = (org: string, id: string) =>
  request<{ change: PortalRecord }>(`${mePath(org)}/bank-changes/${encodeURIComponent(id)}/withdraw`, { method: 'POST' });
export const saveContact = (org: string, body: ContactInput & { version: number }) =>
  request<{ profile: PortalRecord }>(`${mePath(org)}/contact`, { method: 'PUT', body });
export const submitTarget = (org: string, id: string, body: TargetReport & { version: number }) =>
  request<{ target: PortalRecord }>(`${mePath(org)}/targets/${encodeURIComponent(id)}/submit`, { method: 'POST', body });
export const requestBankChange = (org: string, body: BankInput) =>
  request<{ change: PortalRecord }>(`${mePath(org)}/bank-changes`, { method: 'POST', body });

/** HR's JSON text fields (payslip breakdown, adjustments): parsed, or an empty list when absent or broken. */
export function jsonList<T>(raw: unknown): T[] {
  if (typeof raw !== 'string' || !raw.trim()) return [];
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? (v as T[]) : [];
  } catch {
    return [];
  }
}

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** The signed-in person's own records of an owned module (any role), in the module's order. */
export const minePath = (org: string, module: string) => `${mePath(org)}/records/${encodeURIComponent(module)}`;
export type Mine = { items: PortalRecord[] };
