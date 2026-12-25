/**
 * The Website portal's API: the engine's module API for plain records, and the portal's own routes
 * (`/api/o/<org>/careers/...`, `/documents/...`, `/sites/...`, `/navigation/...`) for what needs its rules.
 */
import { listQuery, moduleApi, orgApi, recordApi, request, withQuery, type PortalRecord } from '@dashapp/platform-ui';

export type Rec = PortalRecord;
export type Page<T> = { items: T[]; total: number; page: number; pageSize: number };

export const siteApi = (org: string, path: string) => `${orgApi(org)}/${path}`;
export const post = <T>(org: string, path: string, body?: unknown) => request<T>(siteApi(org, path), { method: 'POST', body: body ?? {} });
export const put = <T>(org: string, path: string, body: unknown) => request<T>(siteApi(org, path), { method: 'PUT', body });
/** Deletes a record through the portal's own route at `path`. */
export const dropAt = (org: string, path: string, rec: Rec) =>
  request<null>(withQuery(siteApi(org, `${path}/${encodeURIComponent(rec.id)}`), `version=${rec.version}`), { method: 'DELETE' });

/** One page (100, the most the engine answers) of a module's records, newest first. */
export const listPath = (org: string, module: string, filters: Record<string, string> = {}, page = 1) =>
  withQuery(moduleApi(org, module), listQuery({ filters, page, pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } }));
/** Every record that matches, page after page, for lists the portal's pages draw themselves. */
export async function loadAll(org: string, module: string, filters: Record<string, string>, signal: AbortSignal): Promise<Rec[]> {
  const items: Rec[] = [];
  let more = true;
  for (let page = 1; more; page += 1) {
    const next = await request<Page<Rec>>(listPath(org, module, filters, page), { signal });
    items.push(...next.items);
    more = next.items.length > 0 && items.length < next.total;
  }
  return items;
}
export const createRecord = (org: string, module: string, values: Record<string, unknown>) =>
  request<Rec>(moduleApi(org, module), { method: 'POST', body: { values } });
export const updateRecord = (org: string, module: string, rec: Rec, values: Record<string, unknown>) =>
  request<Rec>(recordApi(org, module, rec.id), { method: 'PUT', body: { values: { ...rec.values, ...values }, version: rec.version } });
export const deleteRecord = (org: string, module: string, rec: Rec) =>
  request<null>(withQuery(recordApi(org, module, rec.id), `version=${rec.version}`), { method: 'DELETE' });

// ---- Captions of videos ----

/** One line of captions, shown from `start` to `end` (milliseconds). */
export type Cue = { start: number; end: number; text: string };
export type Caption = {
  language: string; label: string; status: 'pending' | 'ready' | 'failed'; source: 'auto' | 'edited'; cues: Cue[]; error: string; provider: string; by: string; at: number;
};
export type VideoCaptions = {
  video: { id: string; title: string; url: string; file: boolean };
  captions: Caption[];
  languages: Array<{ value: string; label: string }>;
};
export const captionsPath = (video: string, language?: string) =>
  `videos/${encodeURIComponent(video)}/captions${language ? `/${encodeURIComponent(language)}` : ''}`;

// ---- Banners and the visitor's choice ----

export type BannerFigures = { impressions: number; clicks: number; linkClicks: number; termsClicks: number; closes: number; ctr: number };
/** A top strip or page banner with where it shows and what visitors who allowed analytics did in `days` days. */
export type BannerRow = { banner: Rec; kind: 'strip' | 'page'; sites: string[]; figures: BannerFigures };
export type BannerTable = { days: number; rows: BannerRow[] };
export type ConsentTotals = { answers: number; acceptAll: number; rejectAll: number; custom: number; analytics: number; marketing: number };
export type ConsentSite = {
  id: string; version: number; name: string | null; key: string; enabled: boolean; policyUrl: string | null; cookieDomain: string | null;
  message: string | null; totals: ConsentTotals;
};
export type ConsentChoice = { site: string; choice: string; analytics: boolean; marketing: boolean; at: string; visitor: string };
export type ConsentOverview = { days: number; totals: ConsentTotals; sites: ConsentSite[]; recent: ConsentChoice[] };

// ---- Careers ----

export type JobStatus = 'draft' | 'open' | 'closed' | 'expired';
export type CareerSettings = {
  hrEmail: string; hrName: string; hrPhone: string; countryCode: string; defaultExpiryDays: number;
  showClosedJobs: boolean; showApplicantCount: boolean; requirePhone: boolean; requireResume: boolean; notifyHr: boolean;
  confirmApplicants: boolean;
};
export type JobRow = { job: Rec; status: JobStatus; imageUrl: string | null; applications: number; applicants: number; newApplications: number; hrEmail: string };
/** `careersUrl` is where the posts are on the organization's site; null without a site that shows them. */
export type JobList = { rows: JobRow[]; settings: CareerSettings; careersUrl: string | null };
export type ApplicationTotals = { applications: number; applicants: number; byStatus: Record<string, number> };
/** One post's numbers; `days` are the last 30. */
export type JobStats = ApplicationTotals & { views: number; uniqueViews: number; days: Array<{ day: string; views: number; applications: number }> };
export const removeJob = (org: string, job: Rec) =>
  request<{ ok: boolean }>(withQuery(siteApi(org, `careers/jobs/${encodeURIComponent(job.id)}`), `version=${job.version}`), { method: 'DELETE' });
export type SettingsAnswer = { settings: CareerSettings; record: Rec | null };

// ---- Forms ----

export type FormSettings = {
  alertEmails: string[]; autoReply: boolean; replySubject: string; replyText: string; welcome: boolean; welcomeSubject: string; welcomeText: string;
  allowFiles: boolean; askQuestion: boolean;
};
export type FormSettingsAnswer = { settings: FormSettings; version: number | null };
/** A file a visitor sent that may not be opened here. */
export type HeldFile = { id: string; name: string; size: number; reason: string; deletedOn: string };
export type HeldFiles = { files: HeldFile[]; canOpen: boolean };
export const heldPath = (org: string, submission: string, id: string) => withQuery(siteApi(org, `held/${encodeURIComponent(id)}`), `submission=${encodeURIComponent(submission)}`);

// ---- Designs ----

export type DesignKind = 'pages' | 'fragments';
export type Draft = { blocks: string; html: string; css: string; js: string };
export type Published = { html: string; css: string; js: string; version: number; publishedAt: string; publishedBy: string };
export type VersionInfo = { version: number; publishedAt: string; publishedBy: string };
export type PlacedComponent = { id: string; key: string; name: string; html: string; css: string };
export type DesignDocument = {
  record: Rec;
  draft: Draft;
  /** The page's own code for the document head; like a site's code it is live at once. */
  headHtml: string;
  published: Published | null;
  updatedAt: string | null;
  versions: VersionInfo[];
  /** The design's site: its CSS, and its id to draw live blocks with. */
  site: { id?: string | null; css: string; fontsHref: string | null; fontUrls: string[] };
  components: PlacedComponent[];
  canEditCode: boolean;
};
export const documentPath = (kind: DesignKind, id: string) => `documents/${kind}/${encodeURIComponent(id)}`;

/** An earlier published design, to look at before bringing it back. */
export type OldVersion = VersionInfo & { html: string; css: string };
/** A link that shows a design to someone who cannot sign in; `url` is known only when it is made. */
export type PreviewLink = { id: string; version: number | null; createdBy: string; createdAt: string; expiresAt: string; url?: string };

// ---- Sites ----

/** What a site holds, for its card. */
export type SiteCounts = { pages: number; published: number; components: number; entries: number; links: number; lastPublishedAt: string | null };
/** Where a component is used. */
export type ComponentUse = { kind: 'header' | 'footer' | 'page' | 'component'; id: string; title: string; live: boolean };
export type SearchEngines = {
  origin: string | null; hidden: boolean; sitemapUrl: string; robotsUrl: string; robots: string;
  addresses: Array<{ path: string; title: string; kind: string; updatedAt: string | null }>;
  leftOut: Array<{ path: string; title: string; reason: string }>;
};

/** Where one of a site's domains stands: served here, proven but pointing elsewhere, not proven, not looked at, or the platform's own. */
export type DomainState = 'works' | 'elsewhere' | 'unproven' | 'unknown' | 'ours';
type DnsRecord = { type: string; name: string; value: string };
export type SiteDomain = { host: string; state: DomainState; found: string[]; checkedAt: string | null; records: [DnsRecord, DnsRecord] };
/** `addresses`: this server's own, for a bare domain's A record. */
export type Domains = { items: SiteDomain[]; addresses: string[]; active: boolean };
/** How far a site is translated: `markets` are its languages and countries with their addresses. */
export type SiteLanguages = {
  main: { language: string; name: string };
  markets: Array<{ market: string; name: string; path: string; url: string | null }>;
  languages: Array<{ language: string; name: string; translated: number; byPeople: number; missing: number }>;
  texts: number; lookedAt: string | null; auto: boolean;
};
/** One text of a site; `by` is the person who translated it, or `ai`. */
export type SiteText = { id: string; text: string; path: string; translation: string | null; by: string | null; at: string | null };
export type SiteTexts = { items: SiteText[]; total: number; page: number; pageSize: number };
/** The ticket or lead another portal made of a submission. */
export type SubmissionLink = { kind: 'support.tickets' | 'crm.leads'; id: string; title: string; state: string };

export type Token = { name: string; value: string; group: string };
export type Font = { family: string; source: 'google' | 'custom'; weights: number[]; italic: boolean; role: string; fallback: string; url: string };
/** A font file of the organization; `url` is public. */
export type OwnFont = { id: string; name: string; url: string; size: number; addedBy: string; addedAt: string };
export type Design = { tokens: Token[]; fonts: Font[]; fontUrls: string[]; baseCss: string };
export type SiteCode = { headHtml: string; bodyEndHtml: string; css: string; js: string };
export type Revision = { revision: number; section: 'design' | 'code'; restoredFrom: number | null; savedBy: string; savedAt: string };
export type SiteDesign = { design: Design; code: SiteCode; fontsHref: string | null; css: string; revisions: Revision[]; canEdit: boolean };

/** A text value of a record ('' when missing). */
export const txt = (rec: Rec | null | undefined, key: string): string => {
  const v = rec?.values[key];
  return typeof v === 'string' ? v : typeof v === 'number' ? String(v) : '';
};
export const num = (rec: Rec | null | undefined, key: string): number | null => {
  const v = rec?.values[key];
  return typeof v === 'number' ? v : null;
};
