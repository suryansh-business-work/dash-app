/** Competitors on the server (`/api/o/:org/competitors…`) and the shapes it answers with. */
import { orgApi, request } from '@dashapp/platform-ui';

export const PARTS = ['reach', 'engagement', 'activity', 'growth', 'reputation', 'web'] as const;
export type Part = (typeof PARTS)[number];
export const PART_NAMES: Record<Part, string> = {
  reach: 'Reach', engagement: 'Engagement', activity: 'Activity', growth: 'Growth', reputation: 'Reputation', web: 'Web presence',
};
export type Scores = Record<Part, number | null>;
export type Facts = {
  followers: number | null; engagement: number | null; postsPerWeek: number | null; growth: number | null;
  rating: number | null; reviews: number | null; pages: number | null;
};
export type Account = { network: string; handle: string };
export type CompetitorInput = {
  name: string; own: boolean; status: string; category: string; website: string; place: string; accounts: Account[]; note: string; rev?: number;
};
export type Competitor = Omit<CompetitorInput, 'rev'> & {
  id: string; rev: number; mapsUrl: string; refreshedAt: string | null; problem: string;
  facts: Facts; parts: Scores; score: number | null; rank: number | null;
};
export type Board = {
  items: Competitor[];
  own: string | null;
  parts: Array<{ id: Part; label: string; weight: number; own: number | null; average: number | null; best: number | null; bestName: string | null }>;
  changes: Array<{ id: string; name: string; kind: 'followers' | 'rating' | 'pages'; value?: number; from?: number; to?: number }>;
  openSuggestions: number;
  refreshedAt: string | null;
};
export type Figure = { network: string; day: string } & Omit<Facts, 'growth'>;
export type Profile = { positioning: string; audience: string; prices: string; tone: string; offers: string };
/** The checks of a website; `own` is the same of ours, null while ours was not checked. */
export type Site = {
  url: string; at: string; score: number; own: number | null;
  checks: Array<{ key: string; label: string; ok: boolean; own: boolean | null; advice: string }>;
};
export type Analysis = { id: string; createdAt: string; summary: string; strengths: string[]; weaknesses: string[]; opportunities: string[]; profile?: Profile; score: number | null };
export type Suggestion = {
  id: string; createdAt: string; competitor: string; competitorName: string; area: string; title: string; reason: string; steps: string[];
  impact: string; effort: string; status: string; assignee: string; task: string; taskStatus?: string | null;
};
export type Detail = {
  competitor: Competitor; average: Scores; own: Scores | null; figures: Figure[];
  pages: Array<{ link: string; title: string; snippet: string; firstSeen: string | null }>;
  analyses: Analysis[]; suggestions: Suggestion[]; site?: Site | null; steps?: Array<{ label: string; ok: boolean; detail: string }>;
};
export type Setup = { weights: Record<Part, number>; auto: boolean; refreshDays: number; what: string; area: string; connected: string[] };
export type Candidate = { id: string; name: string; website: string; place: string; category: string; rating: number | null; reviews: number | null; url: string };
export type Candidates = { items: Candidate[]; found?: number; added?: number };
export type FiguresInput = { network: string; day: string; followers?: number; engagement?: number; postsPerWeek?: number; rating?: number; reviews?: number };

export const boardPath = (org: string) => `${orgApi(org)}/competitors`;
export const competitorPath = (org: string, id: string) => `${boardPath(org)}/${encodeURIComponent(id)}`;
export const setupPath = (org: string) => `${orgApi(org)}/competitor-settings`;
export const candidatesPath = (org: string) => `${orgApi(org)}/competitor-candidates`;
export const suggestionsPath = (org: string) => `${orgApi(org)}/competitor-suggestions`;

const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });
export const saveCompetitor = (org: string, id: string | null, body: CompetitorInput) =>
  (id ? request<Competitor>(competitorPath(org, id), { method: 'PUT', body }) : post<Competitor>(boardPath(org), body));
export const removeCompetitor = (org: string, id: string) => post<unknown>(`${competitorPath(org, id)}/remove`);
export const saveFigures = (org: string, id: string, body: FiguresInput) => post<Detail>(`${competitorPath(org, id)}/figures`, body);
export const refreshCompetitor = (org: string, id: string) => post<Detail>(`${competitorPath(org, id)}/refresh`);
export const analyseCompetitor = (org: string, id: string) => post<Detail>(`${competitorPath(org, id)}/analyse`);
export const checkWebsite = (org: string, id: string) => post<Detail>(`${competitorPath(org, id)}/website`);
export const saveSetup = (org: string, { weights, auto, refreshDays, what, area }: Setup) =>
  request<Setup>(setupPath(org), { method: 'PUT', body: { weights, auto, refreshDays, what, area } });
export const discover = (org: string, body: { what: string; area: string }) => post<Candidates>(candidatesPath(org), body);
export type Looked = {
  network: string; username: string; status: 'found' | 'not-found'; fetchedAt: string; fromCache: boolean; message?: string; note: string;
  profile: { name: string; bio: string; website: string; followers: string; topics: string[] };
  findings: Array<{ signal: string; summary: string; sourceUrls: string[] }>;
  sources: Array<{ title: string; url: string; network: boolean }>;
};
export const lookUp = (org: string, body: { network: string; username: string; place: string; refresh: boolean }) => post<Looked>(`${orgApi(org)}/profiles/lookup`, body);
export const decideCandidate = (org: string, id: string, decision: 'add' | 'dismiss') => post<Candidates>(`${candidatesPath(org)}/${encodeURIComponent(id)}/${decision}`);
export const changeSuggestion = (org: string, id: string, body: { status?: string; assignee?: string; dueDate?: string }) =>
  request<Suggestion>(`${suggestionsPath(org)}/${encodeURIComponent(id)}`, { method: 'PUT', body });
