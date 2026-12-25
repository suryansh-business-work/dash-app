/** Lead research's calls and shapes (server `research/`). */
import { request, type ColumnFilter, type Job, type Tone } from '@dashapp/platform-ui';
import { crmPath, type Duplicate, type Score } from '../api.ts';

export type CandidateStatus = 'new' | 'added' | 'rejected' | 'duplicate';
export type Origin = 'discovery' | 'mcp' | 'manual';
export type Qualification = 'qualified' | 'not-qualified' | 'pending-verification';

export type CandidateRow = {
  id: string; name: string; leadType: string; socialProfile: string; website: string; category: string; city: string; area: string;
  phones: string[]; emails: string[]; score: number | null; classification: string; tone: string; qualification: Qualification;
  duplicates: number; missingEvidence: number; origin: Origin; status: CandidateStatus; job: string; lead: string | null;
  createdAt: string; createdBy: string;
};

export type Source = { kind: string; url: string; title: string; text: string };
export type EvidenceEntry = {
  status: string; evidence?: string; note?: string; source?: string; sources?: string[]; notes?: string; by?: string; at?: string; via?: string; auto?: boolean;
};
export type Skipped = { check: string; item: string; reason: string; code: string };
export type CandidateDetail = {
  candidate: CandidateRow;
  facts: { city: string; area: string; address: string; category: string; phones: string[]; emails: string[]; website: string; socialProfile: string; description: string; company: string };
  sources: Source[];
  duplicates: Duplicate[];
  result: Score | null;
  evidence: Record<string, EvidenceEntry> | null;
  missing: Array<{ key: string; name: string }>;
  skipped: Skipped[];
  outcome: string;
  decision: { by: string | null; at: string | null; note: string | null; lead: string | null };
  version: number;
};

export type ApprovalOutcome = { id: string; name: string; outcome: 'added' | 'duplicate' | 'not-qualified' | 'skipped' | 'failed' | 'rejected'; message: string; lead: string | null };
export type Approval = { added: number; total: number; outcomes: ApprovalOutcome[] };
export type Rejection = { rejected: number; total: number; outcomes: ApprovalOutcome[] };

export type CandidateInput = {
  name: string; leadType: string; company?: string; city?: string; area?: string; address?: string; category?: string; description?: string;
  phones: string[]; emails: string[]; website?: string; socialProfile?: string; sources?: Source[];
};
export type SaveReport = {
  saved: Array<{ id: string; name: string; status: CandidateStatus; duplicates: string[] }>;
  duplicates: Array<{ id: string; name: string; duplicates: string[] }>;
  alreadyQueued: Array<{ name: string; candidate: string; queuedAs: string }>;
  refused: Array<{ name: string; problems: string[] }>;
  counts: { saved: number; duplicates: number; alreadyQueued: number; refused: number };
};

export type DiscoveryRequest = {
  leadType: string; city: string; area: string; category: string; keywords: string; targetCount: number; minScore: number | null;
  sources: string[]; aiEvidence: boolean;
};
export type DiscoveryParams = { request: DiscoveryRequest; target: number; sources: string[]; queries: string[]; searches: Array<{ query: string; source: string }>; planNote: string; aiEvidence: boolean };
export type DiscoveryList = { jobs: Job[]; total: number; configured: boolean; cities: string[]; defaults: Record<string, string[]> };

export const STATUS: Record<CandidateStatus, { label: string; tone: Tone }> = {
  new: { label: 'New', tone: 'info' },
  added: { label: 'Added', tone: 'good' },
  rejected: { label: 'Rejected', tone: 'neutral' },
  duplicate: { label: 'Duplicate', tone: 'warn' },
};
export const ORIGIN: Record<Origin, string> = { discovery: 'Discovery', mcp: 'MCP', manual: 'Manual' };
export const OUTCOME: Record<ApprovalOutcome['outcome'], { label: string; tone: Tone }> = {
  added: { label: 'Added', tone: 'good' },
  duplicate: { label: 'Duplicate', tone: 'warn' },
  'not-qualified': { label: 'Not qualified', tone: 'bad' },
  skipped: { label: 'Skipped', tone: 'neutral' },
  failed: { label: 'Failed', tone: 'bad' },
  rejected: { label: 'Rejected', tone: 'neutral' },
};
export const SOURCE_LABEL: Record<string, string> = { maps: 'Maps', social: 'Social', web: 'Web', manual: 'Manual' };
export const MAX_NOTE = 300;
export const MAX_PICK = 50;

const base = (org: string) => `${crmPath(org)}/research`;

export function queryString(q: { search: string; page: number; pageSize: number; sort: { field: string; dir: 'asc' | 'desc' } | null; filters: readonly ColumnFilter[] }, extra: Record<string, string> = {}): string {
  const p = new URLSearchParams(extra);
  if (q.search.trim()) p.set('q', q.search.trim());
  p.set('page', String(q.page));
  p.set('pageSize', String(q.pageSize));
  if (q.sort) {
    p.set('sort', q.sort.field);
    p.set('dir', q.sort.dir);
  }
  if (q.filters.length) p.set('filters', JSON.stringify(q.filters));
  return `?${p.toString()}`;
}

export const listCandidates = (org: string, qs: string, signal?: AbortSignal) => request<{ rows: CandidateRow[]; total: number }>(`${base(org)}/candidates${qs}`, { signal });
export const getCandidate = (org: string, id: string) => request<CandidateDetail>(`${base(org)}/candidates/${encodeURIComponent(id)}`);
export const saveCandidates = (org: string, candidates: CandidateInput[]) => request<SaveReport>(`${base(org)}/candidates`, { method: 'POST', body: { candidates } });
export const approveCandidates = (org: string, ids: string[], allowUnqualified: boolean, note: string) =>
  request<Approval>(`${base(org)}/approve`, { method: 'POST', body: { ids, allowUnqualified, note } });
export const rejectCandidates = (org: string, ids: string[], note: string) => request<Rejection>(`${base(org)}/reject`, { method: 'POST', body: { ids, note } });
export type Details = { company?: string; category?: string; website?: string; mapLink?: string; phones?: string[] };
/** Puts what was found into the lead it is already, only where the lead has nothing; answers what to tell the person. */
export async function addMissing(org: string, lead: string, from: { candidate: string } | Details): Promise<string> {
  const r = await request<{ name: string; filled: string[] }>(`${base(org)}/merge`, { method: 'POST', body: { lead, ...from } });
  return r.filled.length ? `Added to ${r.name}: ${r.filled.join(', ')}.` : `${r.name} has all of this already.`;
}
export const checkDuplicates = (org: string, input: { phones: string[]; emails: string[]; website: string; socialProfile: string }) =>
  request<{ duplicates: Duplicate[]; queued: Array<{ id: string; name: string }>; isDuplicate: boolean }>(`${base(org)}/check-duplicates`, { method: 'POST', body: input });
export type FoundPlace = {
  title: string; address: string | null; category: string | null; phoneNumber: string | null; website: string | null; rating: number | null; ratingCount: number | null; url: string | null;
  lat: number; lng: number; known: { module: 'leads' | 'companies'; id: string; name: string } | null;
};
export type PlaceSearch = { query: string; page: number; lat?: number; lng?: number; radiusKm?: number; area?: Array<[number, number]> };
export const findPlaces = (org: string, s: PlaceSearch) => request<{ items: FoundPlace[]; outside: number; page: number; more: boolean }>(`${base(org)}/places`, { method: 'POST', body: s });

/** Makes leads of places through the review queue, approved at once: which became leads (by position), and why others did not. */
export async function addPlaces(org: string, places: readonly FoundPlace[], about: { leadType: string; city: string; category: string }): Promise<{ added: number[]; problems: string[] }> {
  const added: number[] = [];
  const problems: string[] = [];
  for (const [i, p] of places.entries()) {
    const url = p.url ?? p.website ?? '';
    const report = await saveCandidates(org, [{
      ...about, category: p.category ?? about.category, name: p.title, address: p.address ?? '', phones: p.phoneNumber ? [p.phoneNumber] : [], emails: [], website: p.website ?? '',
      sources: url ? [{ kind: 'maps', url, title: p.title, text: p.address ?? '' }] : [],
    }]);
    const id = report.saved[0]?.id ?? report.duplicates[0]?.id ?? report.alreadyQueued[0]?.candidate;
    if (!id) {
      problems.push(`${p.title}: ${report.refused[0]?.problems.join(' ')}`);
      continue;
    }
    const { outcomes: [o] } = await approveCandidates(org, [id], true, '');
    if (o!.outcome === 'added') added.push(i);
    else problems.push(`${p.title}: ${o!.message}`);
  }
  return { added, problems };
}
export const listDiscoveries = (org: string) => request<DiscoveryList>(`${base(org)}/discoveries`);
export const startDiscovery = (org: string, r: DiscoveryRequest) => request<{ job: Job; plan: DiscoveryParams }>(`${base(org)}/discoveries`, { method: 'POST', body: r });
export const cancelDiscovery = (org: string, id: string) => request<Job>(`${base(org)}/discoveries/${encodeURIComponent(id)}/cancel`, { method: 'POST' });
export const retryDiscovery = (org: string, id: string) => request<Job>(`${base(org)}/discoveries/${encodeURIComponent(id)}/retry`, { method: 'POST' });

/** Maps a discovery action's error to what a person can do about it. */
export function discoveryError(e: unknown): string {
  const message = e instanceof Error ? e.message : String(e);
  if (/needs a web search provider/i.test(message)) return 'Lead discovery is not set up: an admin needs to connect a web search provider in Integrations.';
  if (/already have \d+ discoveries running/i.test(message)) return message;
  if (/only the person who started/i.test(message)) return 'Only the person who started this discovery can cancel it.';
  if (/still running/i.test(message)) return 'That discovery is still running. Cancel it first or wait for it to finish.';
  return message || 'Something went wrong. Try again.';
}

export type Repeat = {
  id: string; label: string; request: Partial<DiscoveryRequest> | null; everyDays: number; paused: boolean; nextRunAt: string | null; lastRunAt: string | null;
  lastJob: string | null; lastError: string; createdBy: string; createdAt: string | null;
};
export type RepeatList = { repeats: Repeat[]; everyDays: number[]; most: number };
export const EVERY_DAYS = [7, 14, 30, 90] as const;
export const listRepeats = (org: string) => request<RepeatList>(`${base(org)}/repeats`);
export const createRepeat = (org: string, r: DiscoveryRequest, everyDays: number) => request<Repeat>(`${base(org)}/repeats`, { method: 'POST', body: { request: r, everyDays } });
export const changeRepeat = (org: string, id: string, change: { everyDays?: number; paused?: boolean }) =>
  request<Repeat>(`${base(org)}/repeats/${encodeURIComponent(id)}`, { method: 'PUT', body: change });
export const deleteRepeat = (org: string, id: string) => request<{ deleted: boolean }>(`${base(org)}/repeats/${encodeURIComponent(id)}`, { method: 'DELETE' });
