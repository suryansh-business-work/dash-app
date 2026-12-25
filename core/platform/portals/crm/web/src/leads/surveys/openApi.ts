/** Open survey links: what the public page sends, and the dashboard, insights, responses and sharing of a survey. */
import { request, type SurveyAnswers } from '@dashapp/platform-ui';
import { crmPath } from '../../api.ts';
import type { StepperSection, Survey, SurveyFrame, SurveyQuestionDef } from '../detail/tabsApi.ts';
import { query, utcOffset } from '../reports/api.ts';

// ---- The public page ----

export type OpenPage = { title: string; description: string; cover?: string; mode: 'anonymous' | 'verified'; thanks: string; sections: StepperSection[] } & SurveyFrame;
export type VisitState = 'seen' | 'started' | 'waiting' | 'done';
export type Begun = { visit: string; state: VisitState; answers: SurveyAnswers };
export type Sent = { state: VisitState; email?: string; copied?: boolean };

/** The words a link can carry to say where it was posted: `?source=newsletter` (or `utm_source`). */
export function sourceOf(search: string): string {
  const params = new URLSearchParams(search);
  return params.get('source') ?? params.get('utm_source') ?? '';
}

export function deviceOf(agent: string, width: number): 'phone' | 'tablet' | 'computer' {
  if (/iPad|Tablet/i.test(agent)) return 'tablet';
  if (/Mobi/i.test(agent)) return width >= 768 ? 'tablet' : 'phone';
  return 'computer';
}

export const act = <T>(token: string, body: Record<string, unknown>) => request<T>(`/api/t/${encodeURIComponent(token)}`, { method: 'POST', body });

// ---- The team's pages ----

export type Totals = {
  views: number; starts: number; sent: number; completions: number; verified: number; waiting: number;
  startRate: number | null; completionRate: number | null; averageSeconds: number | null;
};
export type Group = { key: string; views: number; completions: number };
export type SurveyTrend = { bucket: 'DAY' | 'WEEK' | 'MONTH'; points: Array<{ period: string; views: number; starts: number; completions: number }> };
type Numbers = { range: string; generatedAt: string; partial: boolean; most: number; totals: Totals; sources: Group[]; devices: Group[]; trend: SurveyTrend };
export type ShareState = NonNullable<Survey['share']>['state'];
export type SurveyDashboard = Numbers & {
  states: Record<ShareState, number>;
  surveys: Array<{ id: string; title: string; state: ShareState; mode: OpenPage['mode']; totals: Totals }>;
};
export type QuestionNumbers = {
  qid: string; type: SurveyQuestionDef['type']; label: string; multi: boolean; scale?: number | null; answered: number; skipped: number;
  options: Array<{ label: string; count: number; share: number | null }>;
  average: number | null; nps: { score: number; promoters: number; passives: number; detractors: number } | null; texts: string[];
};
export type SurveyNumbers = Numbers & { survey: Survey; stopped: Array<{ qid: string; label: string; count: number }>; questions: QuestionNumbers[] };
export type SurveyResponse = {
  id: string; state: Exclude<VisitState, 'seen'>; source: string; device: string; email: string | null; verified: boolean;
  lead: string | null; leadName: string | null; answers: SurveyAnswers; startedAt: string | null; submittedAt: string | null;
  seconds: number | null; stoppedAfter: string | null;
};
export type SurveyResponses = { items: SurveyResponse[]; total: number; page: number; pageSize: number };

export type Period = { range: string; from: string; to: string };
const asked = ({ range, from, to }: Period) => (range === 'custom' ? { range, from, to, utcOffset: utcOffset() } : { range, utcOffset: utcOffset() });
const one = (org: string, id: string) => `${crmPath(org)}/surveys/${encodeURIComponent(id)}`;

export const surveyDashboardPath = (org: string, p: Period) => `${crmPath(org)}/survey-dashboard${query(asked(p))}`;
export const surveyInsightsPath = (org: string, id: string, p: Period) => `${one(org, id)}/insights${query(asked(p))}`;
export const surveyResponsesPath = (org: string, id: string, f: { state: string; email: string; page: number }) => `${one(org, id)}/responses${query(f)}`;
export const shareSurvey = (org: string, id: string, body: { mode: string; thanks: string; closesOn: string; maxAnswers: number | null }) => request<Survey>(`${one(org, id)}/share`, { method: 'PUT', body });
export const stopSurvey = (org: string, id: string) => request<Survey>(`${one(org, id)}/share`, { method: 'DELETE' });
export const deleteSurveyResponse = (org: string, id: string) => request<{ ok: boolean }>(`${crmPath(org)}/survey-responses/${encodeURIComponent(id)}`, { method: 'DELETE' });

// ---- Words ----

export const STATE_LABEL: Record<SurveyResponse['state'], string> = { done: 'Sent', waiting: 'Waiting for the code', started: 'Not finished' };
export const SHARE_LABEL: Record<ShareState, string> = { live: 'Live', closed: 'Closed', none: 'Not shared' };
const DEVICE: Record<string, string> = { phone: 'Phone', tablet: 'Tablet', computer: 'Computer' };
export const deviceLabel = (key: string) => DEVICE[key] ?? 'Unknown';
export const sourceLabel = (key: string) => key || 'No source in the link';

/** "2 min 5 s"; nothing measured is a dash. */
export function timeText(seconds: number | null): string {
  if (seconds === null) return '—';
  const whole = Math.round(seconds);
  const minutes = Math.floor(whole / 60);
  return minutes === 0 ? `${whole} s` : `${minutes} min ${whole % 60} s`;
}
export const answerText = (a: string | string[] | undefined) => (Array.isArray(a) ? a.join(', ') : (a ?? ''));
