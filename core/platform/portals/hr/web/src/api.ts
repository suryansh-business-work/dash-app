/**
 * The HR desk's API (the HR extension, `/api/o/<org>/hr/...`) and the shapes it answers with. Records are the
 * engine's; the JSON kept in longtext fields (pay lines, balances, breakdowns) is read with the parsers below.
 */
import { listQuery, moduleApi, orgApi, recordApi, request, useApi, withQuery, type PortalRecord, type RecordPage } from '@dashapp/platform-ui';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Details } from './people/details.ts';

export type Rec = PortalRecord;

export const hrApi = (org: string, path: string) => `${orgApi(org)}/hr/${path}`;

export const hrPost = <T>(org: string, path: string, body?: unknown) => request<T>(hrApi(org, path), { method: 'POST', body: body ?? {} });
export const hrPut = <T>(org: string, path: string, body: unknown) => request<T>(hrApi(org, path), { method: 'PUT', body });
export const hrDelete = (org: string, path: string) => request<null>(hrApi(org, path), { method: 'DELETE' });

/** A file the server makes from what is sent (a letter before it is saved). */
export async function hrFile(org: string, path: string, body: unknown): Promise<Blob> {
  const answer = await fetch(hrApi(org, path), {
    method: 'POST', credentials: 'same-origin', headers: { 'content-type': 'application/json', 'x-portal-request': '1' }, body: JSON.stringify(body),
  });
  if (!answer.ok) throw new Error(parseJson<{ error?: string }>(await answer.text(), {}).error ?? 'The file could not be made. Try again.');
  return answer.blob();
}

/** The engine's generic module API, for modules the HR desk edits record by record (seats, structures). */
export const createRecord = (org: string, module: string, values: Record<string, unknown>) =>
  request<Rec>(moduleApi(org, module), { method: 'POST', body: { values } });
export const updateRecord = (org: string, module: string, rec: Rec, values: Record<string, unknown>) =>
  request<Rec>(recordApi(org, module, rec.id), { method: 'PUT', body: { values: { ...rec.values, ...values }, version: rec.version } });
/** Brings a deleted record back. */
export const restoreRecord = (org: string, module: string, id: string) => request<Rec>(`${recordApi(org, module, id)}/restore`, { method: 'POST' });

type ListQuery = Parameters<typeof listQuery>[0];

/** Every record of a list, 100 at a time, as `Loaded` takes it; it keeps the last records while loading again. */
export function useEvery(org: string, module: string, list: Pick<ListQuery, 'filters' | 'sort'>, enabled = true) {
  const path = enabled ? withQuery(moduleApi(org, module), listQuery({ ...list, pageSize: 100 })) : null;
  const first = useApi<RecordPage>(path);
  const [rest, setRest] = useState<{ after: RecordPage; items: Rec[]; error: Error | null } | null>(null);
  const kept = useRef<Rec[] | null>(null);
  const { data } = first;
  useEffect(() => {
    if (!path || !data || data.total <= data.items.length) return undefined;
    const controller = new AbortController();
    const load = async () => {
      const items: Rec[] = [];
      for (let page = 2; data.items.length + items.length < data.total; page += 1) {
        const next = await request<RecordPage>(`${path}&page=${page}`, { signal: controller.signal });
        if (next.items.length === 0) break;
        items.push(...next.items);
      }
      return items;
    };
    load().then((items) => setRest({ after: data, items, error: null }), (error: Error) => {
      if (!controller.signal.aborted) setRest({ after: data, items: [], error });
    });
    return () => controller.abort();
  }, [path, data]);
  // The pages after the first count only with the first page they belong to.
  const more = rest?.after === data ? rest : null;
  const whole = useMemo(() => {
    if (!data || data.total <= data.items.length) return data?.items ?? null;
    return more && !more.error ? [...data.items, ...more.items] : null;
  }, [data, more]);
  if (whole) kept.current = whole;
  return { data: whole ?? kept.current, error: first.error ?? more?.error ?? null, loading: !whole, reload: first.reload };
}

// ---- JSON kept in longtext fields ----

export type LineKind = 'earning' | 'deduction' | 'employer';
export type CompLine = { label: string; kind: LineKind; amount: number; targetLinked?: boolean };
export type CompTotals = { fixed: number; variable: number; deductions: number; employer: number; gross: number; net: number; annualCtc: number };
export type Balance = {
  code: string; name: string; paid: boolean; granted: number; carried: number; adjusted: number; taken: number; pending: number;
  available: number | null; closing: number;
};
export type LeaveBalances = { year: number; from: string; to: string; balances: Balance[] };
export type BreakdownLine = { label: string; kind: LineKind; amount: number; targetLinked?: boolean; percent?: number; note?: string };
/** How a salary was worked out: the time typed over, and the tax year behind the month's income tax. */
export type Workings = { basis?: string | null; typed?: number | null; usual?: number; taxYear?: number; yearIncome?: number | null; yearTax?: number | null; withheld?: number; monthsLeft?: number };
export type Adjustment = { label: string; kind: 'earning' | 'deduction'; amount: number; note?: string; taxFree?: boolean; by: string; at: string };
export type RunEvent = { at: string; by: string; action: string; note?: string };
export type HistoryDetail = { field: string; label: string; from: unknown; to: unknown };

/** A longtext JSON value as `T`, or `fallback` when it is empty or not JSON. */
export function parseJson<T>(value: unknown, fallback: T): T {
  if (typeof value !== 'string' || !value.trim()) return fallback;
  try {
    return JSON.parse(value) as T;
  } catch {
    return fallback;
  }
}

export const text = (rec: Rec | null | undefined, key: string): string => {
  const v = rec?.values[key];
  return typeof v === 'string' ? v : '';
};
export const num = (rec: Rec | null | undefined, key: string): number | null => {
  const v = rec?.values[key];
  return typeof v === 'number' ? v : null;
};

// ---- Answers ----

export type Person = { id: string; name: string; jobTitle?: string | null; date: string };
/** A birthday or work anniversary that comes round soon: the day, and how many years it makes. */
export type Yearly = Person & { years: number };
/** Open people work, and today's attendance. */
export type PeopleWork = {
  reviewsOpen: number; reviewsLate: number; trainingsOpen: number; trainingsLate: number; checklistsOpen: number; stepsLate: number;
  /** Documents and benefits that end in the next 30 days. */
  ending: Array<{ id: string; title: string; employee: string; date: string }>;
  attendance: { marks: Array<{ value: string; label: string; count: number }>; unmarked: number };
};
export type Overview = {
  counts: { headcount: number; onboarding: number; active: number; onNotice: number; exited: number; pendingLeave: number; pendingBank: number; draftRuns: number; joinedThisMonth: number; exitedThisMonth: number };
  /** People still here by department, largest first; "" is no department. */
  departments: Array<{ name: string; count: number }>;
  /** Members who use the Employee portal without an employee record (their emails). */
  unrecorded: string[];
  upcomingExits: Person[];
  upcomingJoiners: Person[];
  probationEnding: Person[];
  birthdays: Yearly[];
  anniversaries: Yearly[];
  work: PeopleWork;
  holidays: Array<{ id: string; name: string; date: string; optional?: boolean }>;
  payroll: { id: string; month: string; status: string; payOn: string | null; net: number; blocking: number } | null;
  dueMonths: string[];
};

export type Profile = {
  employee: Rec;
  history: Rec[];
  compensation: Rec[];
  current: CompTotals | null;
  balances: LeaveBalances | null;
  adjustments: Rec[];
  leave: Rec[];
  targets: Rec[];
  lines: Rec[];
  manager: { id: string; name: string } | null;
  reports: Array<{ id: string; name: string; jobTitle?: string | null }>;
  /** Where they sit on the org chart. */
  seats: Array<{ id: string; title: string; structure: { id: string; name: string } }>;
  details: Details;
  emails?: Emails;
};

/** An address of someone and whether they proved it is theirs; `waiting` while a code is out. */
export type EmailState = { address: string; verified: boolean; verifiedAt: string | null; waiting: boolean };
export type Emails = Record<'work' | 'personal', EmailState>;

/** One page of the employee directory: the job only. */
export type Directory = {
  items: Array<{
    id: string; name: string; email: string; employeeCode: string | null; jobTitle: string | null; department: string | null; location: string | null;
    employmentType: string | null; status: string; joinDate: string | null; manager: { id: string; name: string } | null; team: string | null; photo: number | null;
  }>;
  total: number;
  page: number;
  pageSize: number;
  /** Every department in use, for the filter. */
  departments: string[];
  teams: string[];
};

/** A team of the org chart with its seats counted and their monthly cost; optional seats are never budgeted. */
export type TeamRow = {
  id: string; name: string; description: string | null; active: boolean;
  seats: number; filled: number; open: number; optional: number; filledCost: number; openCost: number;
  byEmployment: Array<{ employmentType: string; seats: number; monthlyCost: number }>;
};

/** One period of the analytics. A rate or average is null when there is nothing to take it from. */
export type Figures = {
  headcount: number; joiners: number; leavers: number; attrition: number | null; leaveRequests: number; leaveDays: number;
  approvalRate: number | null; decisionDays: number | null; bankRequests: number;
};
export type Counted = Array<{ key: string; count: number }>;
export type Analytics = {
  days: number; from: string; to: string; previousFrom: string; previousTo: string;
  current: Figures;
  previous: Figures;
  waiting: { onNotice: number; leave: number; bank: number };
  months: Array<{ month: string; joiners: number; leavers: number; headcount: number; leaveDays: number }>;
  departments: Array<{ name: string; headcount: number; joiners: number; leavers: number }>;
  byType: Counted;
  byTenure: Counted;
  leaveByStatus: Counted;
  leaveDaysByType: Array<{ key: string; days: number }>;
  bankByStatus: Counted;
};

export type BalanceRows = { year: number; from: string; to: string; rows: Array<{ employee: { id: string; name: string; email: string; employeeCode?: string | null }; balances: Balance[] }> };
/** `stale` (a draft only): whose pay, leave, targets or bank details changed since the run was worked out. */
export type RunAnswer = { run: Rec; lines: Rec[]; stale?: string[] };
/** HR settings with the code the next hire gets. */
export type SettingsAnswer = { settings: Rec; nextCode: string };
export type LineAnswer = { run: Rec; line: Rec };
