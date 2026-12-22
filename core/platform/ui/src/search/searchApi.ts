import { request } from '../api.ts';
import { appUrl } from '../shell/AppLauncher.tsx';
import { sectionPath } from '../context.ts';
import type { SessionApp, SessionOrg } from '../types.ts';

/** Where a word of the query stood in a record: the field and the text around it. */
export type SearchMatch = { field: string; label: string; text: string };

/** A record a portal found, as `GET /api/o/:org/search` answers (README "Global search"). */
export type RecordHit = {
  module: string; moduleName: string; singular: string; id: string; title: string;
  matches: SearchMatch[]; facts: string[]; score: number; updatedAt: string;
  /** The page of the portal that lists the module; null when no page of this person shows it. */
  section: string | null;
  /** The record it links to that made it a result ("Acme" for a deal of Acme's). */
  via: string | null;
};

/** A page (section) of a portal whose name, heading or module holds the words. */
export type PageHit = { section: string; label: string; group: string | null; module: string | null; description: string | null; score: number };

export type PortalAnswer = {
  portal: { id: string; name: string };
  query: string;
  pages: PageHit[];
  records: RecordHit[];
  modules: Array<{ id: string; name: string; count: number }>;
  truncated: boolean;
};

/** `skipped`: the person may not open that portal here, or it is closed: nothing to say about it. */
export type PortalState = { app: SessionApp; status: 'loading' | 'done' | 'failed' | 'skipped'; answer?: PortalAnswer };

export type SearchOptions = { mode?: 'all' | 'any'; limit?: number; modules?: readonly string[] };

/** The longest a portal may take before the others are shown without it. */
export const PORTAL_TIMEOUT_MS = 8000;

/** Words that carry no meaning in a question (English and Hindi written in Latin letters). */
const FILLER = new Set((
  'a an the of in on at to for from by with and or is are was were be been am do does did has have had it its this that these those '
  + 'me my we our you your i he she they them their who whom whose what which when where why how whether any all some show list find give tell get '
  + 'please about there here than then so as if not no can could would should will shall may might '
  + 'kaun kya kaise kab kahan kitne kitna kitni ka ki ke ko se me mein par pe aur ya hai hain tha thi the wale wali wala jo jin jis us un is ye yeh wo woh '
  + 'mujhe humein hume batao dikhao dikha bata do de'
).split(' '));

/** The words of a question worth looking for: no filler, no word of one letter, at most six, each once. */
export function keywords(question: string): string[] {
  const out: string[] = [];
  for (const word of question.toLowerCase().split(/[^\p{L}\p{N}@._+-]+/u)) {
    const w = word.replace(/^[._+-]+|[._+-]+$/g, '');
    if (w.length > 1 && !FILLER.has(w) && !out.includes(w)) out.push(w);
  }
  return out.slice(0, 6);
}

export function searchParams(query: string, { mode = 'all', limit, modules }: SearchOptions = {}): string {
  const params = new URLSearchParams({ q: query });
  if (mode === 'any') params.set('mode', 'any');
  if (limit) params.set('limit', String(limit));
  if (modules?.length) params.set('modules', modules.join(','));
  return params.toString();
}

const searchPath = (org: string, params: string) => `/api/o/${encodeURIComponent(org)}/search?${params}`;

/**
 * Asks one portal. The open portal is asked as every request is; the others are asked with the person's sign-in
 * (they answer CORS for the portals of the catalog only). Answers `null` for a portal that has nothing to say here.
 */
export async function searchPortal(app: SessionApp, current: boolean, org: string, params: string, signal: AbortSignal): Promise<PortalAnswer | null> {
  if (current) return request<PortalAnswer>(searchPath(org, params), { signal });
  const response = await fetch(`${app.url.replace(/\/+$/, '')}${searchPath(org, params)}`, { credentials: 'include', headers: { accept: 'application/json' }, signal });
  if (response.status === 401 || response.status === 403 || response.status === 503) return null;
  if (!response.ok) throw new Error(`${app.name} answered ${response.status}`);
  return await response.json() as PortalAnswer;
}

/** The portals to ask: the ones of this organization this person may open, the open one first. */
export function portalsToAsk(apps: readonly SessionApp[], org: SessionOrg, currentId: string): SessionApp[] {
  const mine = apps.filter((app) => org.portals.includes(app.id) || app.id === currentId);
  return [...mine.filter((a) => a.id === currentId), ...mine.filter((a) => a.id !== currentId)];
}

/**
 * Asks every portal at once; `onState` hears each one as it answers (they answer at their own speed), and the
 * promise ends when the last has. A portal that is slow, down or says no is `failed` or `skipped`, never the whole search.
 */
export async function searchAll(
  apps: readonly SessionApp[], org: SessionOrg, currentId: string, query: string, options: SearchOptions,
  signal: AbortSignal, onState: (state: PortalState) => void,
): Promise<PortalState[]> {
  const params = searchParams(query, options);
  const asked = portalsToAsk(apps, org, currentId);
  return Promise.all(asked.map(async (app): Promise<PortalState> => {
    const timer = new AbortController();
    const stop = () => timer.abort();
    signal.addEventListener('abort', stop);
    const late = setTimeout(stop, PORTAL_TIMEOUT_MS);
    let state: PortalState;
    try {
      const answer = await searchPortal(app, app.id === currentId, org.slug, params, timer.signal);
      state = answer ? { app, status: 'done', answer } : { app, status: 'skipped' };
    } catch {
      state = { app, status: 'failed' };
    } finally {
      clearTimeout(late);
      signal.removeEventListener('abort', stop);
    }
    if (!signal.aborted) onState(state);
    return state;
  }));
}

/** One line of the results, whatever it is: a page, a record or a portal. */
export type Row = {
  key: string;
  kind: 'page' | 'record' | 'portal';
  title: string;
  /** Where it is: `HR › Employees`. */
  where: string;
  /** What matched, as the person should read it. */
  snippet: string;
  portalId: string;
  portalName: string;
  href: string;
  /** Another portal: the browser leaves this page. */
  external: boolean;
  score: number;
  hit?: RecordHit;
};

/** The address of a page (section) of a portal of this organization. */
export function pageHref(app: SessionApp, org: SessionOrg, currentId: string, section: string | null, record?: { module: string; id: string }): string {
  const tail = record ? `?openRecord=${encodeURIComponent(`${record.module}:${record.id}`)}` : '';
  if (app.id === currentId) return `${sectionPath(org.slug, section ?? undefined)}${tail}`;
  const base = appUrl(app, org);
  return `${base}${section && section !== 'overview' ? `/${encodeURIComponent(section)}` : ''}${tail}`;
}

/** Everything a portal found as rows. */
export function rowsOf(state: PortalState, org: SessionOrg, currentId: string): Row[] {
  const { app, answer } = state;
  if (!answer) return [];
  const external = app.id !== currentId;
  const pages: Row[] = answer.pages.map((page) => ({
    key: `${app.id}/page/${page.section}`, kind: 'page', title: page.label, where: [app.name, page.group].filter(Boolean).join(' › '),
    snippet: page.description ?? '', portalId: app.id, portalName: app.name, href: pageHref(app, org, currentId, page.section), external, score: page.score,
  }));
  const records: Row[] = answer.records.map((hit) => ({
    key: `${app.id}/${hit.module}/${hit.id}`, kind: 'record', title: hit.title, where: `${app.name} › ${hit.moduleName}`,
    snippet: hit.via ? hit.matches[0]?.text ?? hit.via : hit.matches[0]?.text ?? hit.facts[0] ?? '',
    portalId: app.id, portalName: app.name, href: pageHref(app, org, currentId, hit.section, { module: hit.module, id: hit.id }), external, score: hit.score, hit,
  }));
  return [...pages, ...records];
}

/** Portals whose name or summary holds every word: a way to open them, whatever they found. */
export function portalRows(apps: readonly SessionApp[], org: SessionOrg, currentId: string, query: string): Row[] {
  const words = keywords(query);
  if (words.length === 0) return [];
  return apps
    .filter((app) => org.portals.includes(app.id) && app.id !== currentId)
    .filter((app) => words.every((w) => `${app.name} ${app.summary}`.toLowerCase().includes(w)) && words.some((w) => app.name.toLowerCase().includes(w)))
    .map((app) => ({
      key: `${app.id}/portal`, kind: 'portal' as const, title: app.name, where: '', snippet: app.summary, portalId: app.id, portalName: app.name,
      href: appUrl(app, org), external: true, score: 60,
    }));
}

/** The facts the AI is given for a row, as `POST /search/ask` takes them. */
export function sourceOf(row: Row) {
  const hit = row.hit;
  const facts = [...(hit?.via ? [`Linked to: ${hit.via}`] : []), ...(hit?.facts ?? [])];
  return { portal: row.portalName, module: hit?.moduleName ?? '', title: row.title, facts };
}

export type Asked = { answer: string; sources: number[]; followUps: string[] };

export function ask(org: string, question: string, rows: readonly Row[]): Promise<Asked> {
  return request<Asked>(`/api/o/${encodeURIComponent(org)}/search/ask`, { method: 'POST', body: { question, results: rows.map(sourceOf) } });
}

/** The records to hand to the AI: the best ones, but never only one portal's. */
export function pickSources(states: readonly PortalState[], org: SessionOrg, currentId: string, most = 24, perPortal = 8): Row[] {
  const lists = states.map((s) => rowsOf(s, org, currentId).filter((r) => r.kind === 'record').sort((a, b) => b.score - a.score).slice(0, perPortal));
  return lists.flat().sort((a, b) => b.score - a.score).slice(0, most);
}
