/** The Marketing portal's own API (`/api/o/:org/...` routes of its server) and the shapes it answers with. */
import { moduleApi, orgApi, recordApi, request, type PortalRecord, type RecordValues } from '@dashapp/platform-ui';

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
export const list = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []);
const enc = encodeURIComponent;

/** India's clock, the portal's default, in minutes east of UTC; pages send the viewer's own offset. */
export const tzOffset = (): number => -new Date().getTimezoneOffset();

export type Page<T = PortalRecord> = { items: T[]; total: number; page: number; pageSize: number };

// ---- Records ----
export const createRecord = (org: string, module: string, values: RecordValues) =>
  request<PortalRecord>(moduleApi(org, module), { method: 'POST', body: { values } });
export const updateRecord = (org: string, module: string, r: PortalRecord, values: RecordValues) =>
  request<PortalRecord>(recordApi(org, module, r.id), { method: 'PUT', body: { values: { ...r.values, ...values }, version: r.version } });
export const deleteRecord = (org: string, module: string, r: PortalRecord) =>
  request<unknown>(`${recordApi(org, module, r.id)}?version=${r.version}`, { method: 'DELETE' });

// ---- Links ----
export type LinkStats = {
  totalClicks: number;
  uniqueVisitors: number;
  countries: number;
  minimised: number;
  lastClick: number | null;
  daily: Array<[string, number]>;
  breakdowns: Record<string, Array<[string, number]>>;
};
export type LinkDetail = { link: PortalRecord; shortUrl: string; tagged: string; stats: LinkStats; recent: unknown[] };
export type LinkPolicy = {
  ownDomains: string[];
  blockedDomains: string[];
  retentionDays: number;
  honourConsent: boolean;
  saltRotatedAt: string | null;
  lastPurgeAt: string | null;
  lastPurged: number;
  stored: number;
  pastRetention: number;
  minimised: number;
  limits: { min: number; max: number };
};
export type NewLink = {
  label: string;
  destination: string;
  channel: string;
  channelOther?: string;
  medium: string;
  mediumOther?: string;
  campaign?: string;
  code?: string;
  previewTitle?: string;
  previewDescription?: string;
  previewImage?: string;
};
export const linksPath = (org: string) => `${orgApi(org)}/links`;
export const createLink = (org: string, body: NewLink) => request<{ link: PortalRecord; shortUrl: string }>(`${linksPath(org)}/new`, { method: 'POST', body });
export const updateLink = (org: string, id: string, body: NewLink) => request<{ link: PortalRecord }>(`${linksPath(org)}/${enc(id)}`, { method: 'PUT', body });
/** What the destination says of itself: the card chat apps show for it. */
export type LinkPage = { title: string; description: string; image: string; site: string };
export const readLinkPage = (org: string, url: string) => request<LinkPage>(`${linksPath(org)}/page`, { method: 'POST', body: { url } });
export const linkStatsPath = (org: string, id: string, days: number) => `${linksPath(org)}/${enc(id)}/stats?days=${days}`;
/** What people did after a click, through the script on the destination's website. */
export type JourneyStep = { kind: string; page: string; value: number | null; at: string };
export type JourneyClick = {
  id: string; at: string; platform: string | null; device: string | null; browser: string | null; country: string | null; city: string | null; private: boolean; steps: JourneyStep[];
};
export type LinkJourneys = { clicks: number; value: number; funnel: Array<{ kind: string; clicks: number; share: number }>; rows: JourneyClick[] };
export const journeysPath = (org: string, id: string, days: number) => `${linksPath(org)}/${enc(id)}/journeys?days=${days}`;
export const eraseClicks = (org: string, id: string) => request<{ erased: number }>(`${linksPath(org)}/${enc(id)}/erase`, { method: 'POST', body: {} });
export const policyPath = (org: string) => `${linksPath(org)}/policy`;
export const savePolicy = (org: string, body: { retentionDays: number; honourConsent: boolean; blockedDomains: string; ownDomains: string }) =>
  request<LinkPolicy>(policyPath(org), { method: 'PUT', body });
export const sweepNow = (org: string) => request<{ deleted: number }>(`${policyPath(org)}/sweep`, { method: 'POST', body: {} });
export const rotateSalt = (org: string) => request<LinkPolicy>(`${policyPath(org)}/rotate`, { method: 'POST', body: {} });

// ---- Audiences ----
export type Rule = { field: string; op: string; value?: string; values?: string[] };
export type Group = { match: 'all' | 'any'; rules: Rule[] };
export type Counts = { total: number; withEmail: number; withPhone: number; uniqueEmails: number; optedOut: number };
export type MemberRow = PortalRecord & { mark?: string | null };
export type Members = { items: MemberRow[]; total: number; page: number; pageSize: number; counts?: Counts; list?: PortalRecord };
export const audiencesPath = (org: string) => `${orgApi(org)}/audiences`;
export const previewAudience = (org: string, body: { kind: string; rules: Group[]; match: string; search: string; tz: number }) =>
  request<{ counts: Counts; sample: PortalRecord[] }>(`${audiencesPath(org)}/preview`, { method: 'POST', body });
export const membersPath = (org: string, id: string, q: string, page: number) =>
  `${audiencesPath(org)}/${enc(id)}/members?page=${page}&tz=${tzOffset()}${q ? `&q=${enc(q)}` : ''}`;
export const candidatesPath = (org: string, id: string, q: string) => `${audiencesPath(org)}/${enc(id)}/candidates?tz=${tzOffset()}${q ? `&q=${enc(q)}` : ''}`;
export const changeMembers = (org: string, id: string, body: { add?: string[]; remove?: string[] }) =>
  request<{ list: PortalRecord }>(`${audiencesPath(org)}/${enc(id)}/members`, { method: 'POST', body: { ...body, tz: tzOffset() } });
export const refreshAudience = (org: string, id: string) =>
  request<{ list: PortalRecord }>(`${audiencesPath(org)}/${enc(id)}/refresh`, { method: 'POST', body: { tz: tzOffset() } });
export const duplicateAudience = (org: string, id: string, name: string) =>
  request<{ list: PortalRecord }>(`${audiencesPath(org)}/${enc(id)}/duplicate`, { method: 'POST', body: { name, tz: tzOffset() } });

// ---- Outreach ----
export type Step = { kind: 'email' | 'whatsapp' | 'task' | 'wait'; waitDays?: number; subject?: string; body?: string; template?: string; params?: string[] };
export type SequenceOverview = { items: Array<{ id: string; sentToday: number; counts: Record<string, number> }> };
export const sequencesPath = (org: string) => `${orgApi(org)}/sequences`;
export const switchSequence = (org: string, id: string, active: boolean) =>
  request<{ sequence: PortalRecord }>(`${sequencesPath(org)}/${enc(id)}/switch`, { method: 'POST', body: { active } });
export type EnrollInput = { contacts?: string[]; audience?: string; stage?: string; city?: string; dryRun?: boolean };
export type EnrollResult = { enrolled: number; already: number; skipped: number; dryRun: boolean };
export const enroll = (org: string, id: string, body: EnrollInput) =>
  request<EnrollResult>(`${sequencesPath(org)}/${enc(id)}/enroll`, { method: 'POST', body: { ...body, tz: tzOffset() } });
export const enrollmentAction = (org: string, id: string, action: 'pause' | 'resume' | 'remove') =>
  request<unknown>(`${orgApi(org)}/enrollments/${enc(id)}/${action}`, { method: 'POST', body: {} });
export const completeTask = (org: string, id: string, note: string, skipped = false) =>
  request<{ task: PortalRecord }>(`${orgApi(org)}/tasks/${enc(id)}/complete`, { method: 'POST', body: { note, ...(skipped && { skipped }) } });

// ---- Coupons ----
export type Quote = { code: string; original: number; discount: number; total: number; discountPct: number };
export type CouponUsage = {
  redeemed: number;
  maxUses: number | null;
  left: number | null;
  members: number;
  discountGiven: number;
  redemptions: Array<{ at: string; email: string; reference: string; original: number; discount: number; total: number }>;
};
export const couponsPath = (org: string) => `${orgApi(org)}/coupons`;
export const quoteCoupon = (org: string, code: string, amount: number) =>
  request<Quote>(`${couponsPath(org)}/quote`, { method: 'POST', body: { code, amount, utcOffsetMinutes: tzOffset() } });
export const couponUsagePath = (org: string, id: string) => `${couponsPath(org)}/${enc(id)}/usage`;

// ---- Social ----
export type CalendarItem = { id: string; module: 'posts' | 'content' | 'campaigns' | 'notifications'; title: string | null; at?: string; day: string; endDay?: string; status: string | null; network?: string | null; labels?: string[]; movable: boolean };
export type CalendarAnswer = { items: CalendarItem[]; connectedAccounts: number };
export const calendarPath = (org: string, from: string, to: string) => `${orgApi(org)}/calendar?from=${from}&to=${to}&tz=${tzOffset()}`;
export type MoveInput = { to?: string; day?: string; amount?: number; unit?: string };
export const movePost = (org: string, id: string, body: MoveInput) =>
  request<{ post: PortalRecord }>(`${orgApi(org)}/calendar/posts/${enc(id)}/move`, { method: 'POST', body: { ...body, tz: tzOffset() } });
export const submitPost = (org: string, id: string) => request<unknown>(`${orgApi(org)}/posts/${enc(id)}/submit`, { method: 'POST', body: {} });
export type ApprovalSummary = { awaiting: number; runningNow: number; failedThisWeek: number; medianDecisionHours: number | null };
/** Which work of members waits for a yes. */
export type ApprovalRules = { replies: boolean };
export const approvalRulesPath = (org: string) => `${orgApi(org)}/approvals/rules`;
export const saveApprovalRules = (org: string, body: ApprovalRules) => request<ApprovalRules>(approvalRulesPath(org), { method: 'PUT', body });
/** For whoever asked: nobody has to decide it any more. */
export const withdrawApproval = (org: string, id: string) => request(`${orgApi(org)}/approvals/${enc(id)}/withdraw`, { method: 'POST', body: {} });
export const approvalsSummaryPath = (org: string) => `${orgApi(org)}/approvals/summary`;
export const decide = (org: string, id: string, decision: string, note: string) =>
  request<{ approval: PortalRecord; post: PortalRecord | null }>(`${orgApi(org)}/approvals/${enc(id)}/decide`, { method: 'POST', body: { decision, note } });
export type InboxCounts = { open: number; flagged: number; unassigned: number; mine: number };
export const inboxSummaryPath = (org: string) => `${orgApi(org)}/inbox/summary`;

// ---- Preferences ----
export type PreferenceSummary = {
  days: number;
  optOuts: number;
  cameBack: number;
  peopleOptedOut: number;
  fullyOptedOut: number;
  byCategory: Array<{ category: string; label: string; optOuts: number; optIns: number }>;
  bySource: Array<{ source: string; optOuts: number; optIns: number }>;
  log: Array<{ at: string; email: string; name: string; category: string; /** The name of one of the organization's own kinds. */ label?: string | null; action: string; via: string; by: string; reason: string | null }>;
};
export const preferencesPath = (org: string, days: number) => `${orgApi(org)}/preferences/summary?days=${days}`;
export const setPreference = (org: string, body: { email: string; category: string; enabled: boolean; reason?: string }) =>
  request<{ changed: number }>(`${orgApi(org)}/preferences/set`, { method: 'POST', body });

// ---- Insights ----
export type Tally = Array<{ key: string; count: number }>;
export type Insight = { key: string; severity: 'error' | 'warning' | 'success' | 'info'; text: string; section: string | null };
/** What AI took: together and by feature, agent, person and model; dollars leave out the questions without a price. */
export type AiRow = { key: string; name: string; calls: number; failed: number; tokens: number; usd: number; unpriced: number };
export type AiSpend = { calls: number; failed: number; tokens: number; usd: number; unpriced: number; byFeature: AiRow[]; byAgent: AiRow[]; byPerson: AiRow[]; byModel: AiRow[] };
export type Analytics = {
  from: string;
  to: string;
  days: number;
  empty: boolean;
  series: { days: string[]; engagement: number[]; posts: number[]; clicks: number[]; contacts: number[] };
  overview: {
    followers: number;
    followerGrowth: number;
    posts: number;
    engagement: number;
    engagementRate: number;
    views: number;
    linkClicks: number;
    newContacts: number;
    converted: number;
    flaggedComments: number;
    emailOpenRate: number;
    emailClickRate: number;
  };
  funnel: { steps: Array<{ stage: string; reached: number; conversion: number }>; timeInStage: Array<{ stage: string; hours: number }> };
  content: {
    topPosts: Array<{ id: string; title: string | null; network: string | null; day: string; engagement: number; rate: number; views: number | null; postUrl: string | null }>;
    byNetwork: Array<{ network: string; posts: number; engagement: number; engagementRate: number }>;
    byHour: number[];
    bestHour: number | null;
    byWeekday: number[];
    bestWeekday: number | null;
    byStatus: Tally;
    byFormat: Tally;
  };
  social: {
    accounts: Array<{ id: string; name: string | null; network: string | null; handle: string | null; followers: number; growth: number; history: Array<number | null>; posts: number; engagement: number; engagementRate: number; status: string | null }>;
    sentiment: Tally;
    inboxByStatus: Tally;
  };
  contacts: { byOrigin: Tally; byStage: Tally; byCity: Tally; total: number; withEmail: number; withPhone: number; optedOut: number };
  automation: { runs: number; completed: number; partial: number; failed: number; successRate: number; ai: AiSpend; byWorkflow: Tally; enrollments: Tally; tasks: Tally };
  links: Array<{ id: string; label: string | null; clicks: number }>;
};
export const analyticsPath = (org: string, from: string, to: string, networks: string[]) =>
  `${orgApi(org)}/analytics?from=${from}&to=${to}&tz=${tzOffset()}${networks.length ? `&networks=${enc(networks.join(','))}` : ''}`;
/** The funnel of one lead type, one source or both; "none" is the contacts without one. */
export type FunnelGroup = { key: string; contacts: number; converted: number; conversion: number };
export type Funnel = {
  contacts: number; lost: number; leadType: string; origin: string;
  steps: Array<{ stage: string; reached: number; conversion: number }>; timeInStage: Array<{ stage: string; hours: number }>;
  byType: FunnelGroup[]; bySource: FunnelGroup[]; choices: { leadTypes: string[]; origins: string[] };
};
export const funnelPath = (org: string, from: string, to: string, leadType: string, origin: string) =>
  `${orgApi(org)}/analytics/funnel?from=${from}&to=${to}&tz=${tzOffset()}${leadType ? `&leadType=${enc(leadType)}` : ''}${origin ? `&origin=${enc(origin)}` : ''}`;
export type Dashboard = { insights: Insight[]; pipeline: Array<{ status: string; count: number }>; links: Array<{ id: string; label: string | null; clicks: number }> };
export const insightsPath = (org: string) => `${orgApi(org)}/insights?tz=${tzOffset()}`;
export type Run = { id: string; workflow: string; name: string; trigger: string; status: string; startedAt: string; finishedAt: string; seconds: number; steps: Array<{ label: string; ok: boolean; detail: string }> };
export type Runs = { items: Run[]; total: number; page: number; pageSize: number; failedThisWeek: number };
export type RunDetail = Run & {
  by: string; error: string; retries: number; agentName: string; canCancel: boolean; cancelRequested: boolean; canRetry: boolean;
  ai: { calls: number; failed: number; tokens: number; usd: number; unpriced: number };
  calls: Array<{ service: string; what: string; at: string; ms: number; ok: boolean; error: string }>;
};
export const runPath = (org: string, id: string) => `${orgApi(org)}/runs/${enc(id)}`;
export const cancelRun = (org: string, id: string) => request<RunDetail>(`${runPath(org, id)}/cancel`, { method: 'POST', body: {} });
export const retryRun = (org: string, id: string) => request<unknown>(`${runPath(org, id)}/retry`, { method: 'POST', body: {} });
export const runsPath = (org: string, status: string, page: number) => `${orgApi(org)}/runs?page=${page}${status ? `&status=${enc(status)}` : ''}`;
