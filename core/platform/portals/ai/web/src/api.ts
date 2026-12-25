/** The AI portal's own API (`/api/o/:org/...`) and the shapes it answers with. */
import { moduleApi, orgApi, recordApi, request, type FlowGraph, type FlowIssue, type PortalRecord, type RecordPage } from '@dashapp/platform-ui';

export type Totals = {
  calls: number;
  successCalls: number;
  failedCalls: number;
  skippedCalls: number;
  errorRate: number;
  promptTokens: number;
  completionTokens: number;
  totalTokens: number;
  costUsd: number;
  avgDurationMs: number;
  activeUsers: number;
  unpricedCalls: number;
};

export type Change = {
  calls: number | null;
  costUsd: number | null;
  totalTokens: number | null;
  activeUsers: number | null;
  avgDurationMs: number | null;
  errorRatePoints: number | null;
};

export type Day = {
  date: string;
  calls: number;
  successCalls: number;
  failedCalls: number;
  skippedCalls: number;
  totalTokens: number;
  costUsd: number;
  avgDurationMs: number;
  activeUsers: number;
};

export type Group = {
  key: string;
  name: string;
  calls: number;
  skippedCalls: number;
  failedCalls: number;
  failureRate: number;
  totalTokens: number;
  costUsd: number;
  avgDurationMs: number;
  lastAt: string | null;
};

export type Count = { key: string; count: number };

/** One call to a model, as every list shows it. */
export type CallRow = {
  id: string;
  at: string;
  status: 'success' | 'failed' | 'skipped';
  task: string;
  feature: string | null;
  featureName: string | null;
  model: string;
  provider: string;
  person: string;
  channel: string;
  app: string;
  tokens: number;
  tokensIn: number;
  tokensOut: number;
  costUsd: number;
  priced: boolean;
  durationMs: number;
  error: string;
};
export type CallDetail = CallRow & {
  system: string | null;
  request: string | null;
  answer: string | null;
  device: string;
  agent: string | null;
  httpStatus: number | null;
  prompt: string | null;
  reported: boolean;
};
export type Page<T> = { items: T[]; total: number; page: number; pageSize: number };

export type Overview = {
  rangeDays: number;
  since: string;
  until: string;
  totals: Totals;
  previous: Totals;
  change: Change;
  daily: Day[];
  byModel: Group[];
  byFeature: Group[];
  byPerson: Group[];
  byChannel: Group[];
  byApp: Group[];
  byProvider: Group[];
  recentErrors: CallRow[];
  latest: CallRow[];
  unpricedModels: string[];
  monitoring: { scanned: number; flagged: number; blocked: number; failed: number; byRisk: Count[] };
  automation: { runs: number; completed: number; failed: number; inProgress: number; byStatus: Count[]; byChannel: Count[]; activeFlows: number; totalFlows: number };
};

export type FeaturePrompt = { id: string; title: string; role: string; edited: boolean; inLibrary: boolean };

export type FeatureRow = {
  id: string;
  key: string;
  name: string;
  area: string;
  enabled: boolean;
  model: string;
  description: string;
  whenOff: string;
  switchedBy: string | null;
  switchedAt: string | null;
  version: number;
  prompts: FeaturePrompt[];
  calls: number;
  failedCalls: number;
  skippedCalls: number;
  promptTokens: number;
  completionTokens: number;
  totalTokens: number;
  costUsd: number;
  avgDurationMs: number;
  unpricedCalls: number;
  lastCalledAt: string | null;
};

export type FeatureTotals = {
  featuresTotal: number;
  featuresEnabled: number;
  featuresUsed: number;
  calls: number;
  failedCalls: number;
  skippedCalls: number;
  totalTokens: number;
  costUsd: number;
  avgDurationMs: number;
  unpricedCalls: number;
};

export type FeatureArea = { area: string; features: number; enabled: number; calls: number; failedCalls: number; totalTokens: number; costUsd: number; avgDurationMs: number };
export type FeaturesDashboard = { rangeDays: number; totals: FeatureTotals; areas: FeatureArea[]; daily: Day[]; features: FeatureRow[] };
export type FeatureDetail = { rangeDays: number; feature: FeatureRow; daily: Day[]; byModel: Group[]; byPerson: Group[]; recent: CallRow[] };

export type KindCount = { key: string; feature: number; library: number };
export type PromptStat = {
  id: string;
  key: string;
  kind: string;
  role: string;
  title: string;
  category: string;
  model: string;
  status: string;
  tokenCount: number;
  edited: boolean | null;
  updatedAt: string;
  features: string[];
  calls: number;
  failedCalls: number;
  totalTokens: number;
  costUsd: number;
};
export type Library = {
  rangeDays: number;
  featurePrompts: number;
  systemPrompts: number;
  userPrompts: number;
  libraryPrompts: number;
  approvedLibraryPrompts: number;
  editedFeaturePrompts: number;
  featuresTotal: number;
  featuresWithPrompt: number;
  byCategory: KindCount[];
  byModel: KindCount[];
  prompts: PromptStat[];
};

/** A prompt of the library. */
export type PromptRow = {
  id: string;
  version: number;
  title: string;
  key: string | null;
  kind: 'feature' | 'library';
  role: 'system' | 'user';
  category: string;
  description: string;
  model: string;
  status: 'draft' | 'approved' | 'deprecated';
  owner: string | null;
  tags: string[];
  prompt: string;
  variables: string[];
  tokens: number;
  edited: boolean;
  archived: boolean;
  updatedAt: string;
  updatedBy: string;
  canEdit: boolean;
  hits: number;
  score: number | null;
};
export type PromptPage = Page<PromptRow> & { counts: { feature: number; library: number; archived: number } };
export type Review = { score: number; summary: string; strengths: string[]; improvements: string[]; at: string; by: string; stale: boolean };
export type PromptDetail = Omit<PromptRow, 'score'> & {
  required: string[];
  defaultPrompt: string | null;
  review: Review | null;
  rangeDays: number;
  /** Who sends it and what it cost: for admins only. */
  features?: FeatureRow[];
  totals?: Totals;
  usage?: Day[];
};
export type PromptVersion = { version: number; current: boolean; at: string; by: string; changed: string[]; title: string; prompt: string; model: string; role: string };
export type PromptAnalytics = { rangeDays: number; total: number; people: number; daily: Array<{ date: string; count: number }>; byAction: Count[]; byTarget: Count[]; byPerson: Count[] };
export type Preview = { variables: string[]; missing: string[]; rendered: string; tokens: number };
export type Share = {
  id: string;
  status: 'active' | 'used' | 'expired' | 'revoked';
  uses: number;
  createdBy: string;
  createdAt: string;
  expiresAt: string | null;
  /** Only in the answer that made it. */
  url?: string;
};

export type Scope = 'person' | 'channel' | 'app';
export type AllowanceState = 'ok' | 'near' | 'reached' | 'blocked' | 'unlimited';
export type Allowance = {
  scope: Scope;
  key: string;
  limitUsd: number | null;
  limitTokens: number | null;
  bonusUsd: number;
  usedUsd: number;
  usedTokens: number;
  calls: number;
  blockedCalls: number;
  percent: number;
  state: AllowanceState;
  custom: boolean;
  note: string;
  lastAt: string | null;
  ruleId?: string;
};

export type LimitSettings = {
  enabled: boolean;
  period: 'day' | 'week' | 'month';
  defaultPersonUsd: number;
  defaultPersonTokens: number | null;
  defaultChannelUsd: number;
  exemptFeatures: string[];
  emailAdmins: boolean;
  emailPeople: boolean;
  alertEmails: string[];
  utcOffsetMinutes: number;
  keepCallsDays: number;
  keepTexts: boolean;
};

/** The organization's own budget for the calendar month. */
export type Budget = { limitUsd: number | null; warnPercent: number; usedUsd: number; percent: number; state: AllowanceState; month: string; resetsAt: string };

export type LimitsOverview = {
  settings: LimitSettings;
  budget: Budget;
  period: string;
  periodStart: string;
  resetsAt: string;
  channels: Allowance[];
  apps: Allowance[];
  people: Allowance[];
  counts: { near: number; reached: number; blocked: number };
  pendingRequests: number;
  totals: Totals;
  subscriptions: Totals;
  unpricedModels: string[];
};

export type MyLimit = {
  allowance: Allowance;
  usedText: string;
  limitText: string;
  period: string;
  resetsAt: string;
  enabled: boolean;
  /** Members see whether the organization's budget is used up, not what it is. */
  budget: Pick<Budget, 'state' | 'resetsAt'>;
  requests: PortalRecord[];
};

/** What one person used. */
export type PersonUsage = {
  rangeDays: number;
  name: string;
  allowance: Allowance;
  usedText: string;
  limitText: string;
  resetsAt: string;
  totals: Totals;
  daily: Day[];
  byFeature: Group[];
  byModel: Group[];
  byApp: Group[];
  requests: PortalRecord[];
  latest: CallRow[];
};

export type History = {
  rangeDays: number;
  totals: Totals;
  daily: Day[];
  byPerson: Group[];
  byChannel: Group[];
  byApp: Group[];
  byDevice: Group[];
  byFeature: Group[];
  byModel: Group[];
};
/** What the AI apps people bring did with the portals' tools. */
export type ToolGroup = { key: string; calls: number; failedCalls: number; people: number; lastAt: string | null };
export type OwnTools = {
  calls: number;
  failedCalls: number;
  writes: number;
  people: number;
  daily: Array<{ date: string; calls: number }>;
  byPerson: ToolGroup[];
  byApp: ToolGroup[];
  byClient: ToolGroup[];
  byTool: ToolGroup[];
};
export type Subscriptions = { rangeDays: number; totals: Totals; daily: Day[]; byPerson: Group[]; byModel: Group[]; tools: OwnTools };
/** The limit that stopped a call. */
export type Refusal = {
  scope: 'person' | 'channel' | 'app' | 'organization'; key: string; reason: 'usd' | 'tokens' | 'blocked'; limitUsd: number | null; limitTokens: number | null; usedUsd: number; usedTokens: number;
  period: 'day' | 'week' | 'month'; resetsAt: string; message: string;
};

export type Models = { rangeDays: number; totals: Totals; allTime: { calls: number; totalTokens: number; costUsd: number }; daily: Day[]; byTask: Group[]; byModel: Group[]; unpricedModels: string[]; rates: PortalRecord[]; providerPrices: Record<string, { input: number; output: number }> };

export type TestStep = { node: string; kind: string; exit: string | null; note: string; at?: string; said?: Said };
/** A message of a test run, as the contact would see it. */
export type Said = { contact: boolean; subject: string; text: string };
/** What the flow builder offers in its lists. */
export type FlowOptions = {
  templates: Array<{ name: string; language: string; status: string; variables: number }>;
  numbers: Array<{ id: string; label: string; number: string }>;
  mailboxes: string[];
  prompts: Array<{ id: string; title: string }>;
};
export const flowOptionsPath = (org: string) => `${api(org)}/flows/options`;

export type TestRun = { status: string; steps: TestStep[]; vars: Record<string, string>; error: string | null };

/** What people read where they upload pictures AI checks. */
export type Notice = { shown: boolean; label: string; title: string; intro: string; points: string[]; footnote: string; close: string };

export type MonitoringView = {
  id: string | null;
  version: number | null;
  values: Record<string, unknown>;
  imagePromptText: string;
};

const api = (org: string) => orgApi(org);
const days = (n: number) => `?days=${n}`;
export const query = (path: string, values: Record<string, string | number>) => {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(values)) if (String(v).trim()) q.set(k, String(v).trim());
  return `${path}?${q.toString()}`;
};

export const overviewPath = (org: string, n: number) => `${api(org)}/overview${days(n)}`;
export const featuresPath = (org: string, n: number) => `${api(org)}/features/dashboard${days(n)}`;
export const featurePath = (org: string, id: string, n: number) => `${api(org)}/features/${encodeURIComponent(id)}${days(n)}`;
export const libraryPath = (org: string, n: number) => `${api(org)}/prompts/dashboard${days(n)}`;
export const limitsPath = (org: string) => `${api(org)}/limits`;
/** Has the AI look at the picture of an upload check again. */
export const lookAgain = (org: string, check: string) => request<PortalRecord>(`${api(org)}/checks/${encodeURIComponent(check)}/look`, { method: 'POST', body: {} });
export const settleCheck = (org: string, check: string, allow: boolean) => request<PortalRecord>(`${api(org)}/checks/${encodeURIComponent(check)}/settle`, { method: 'POST', body: { allow } });
export const followProvider = (org: string, rate: string) => request<PortalRecord>(`${api(org)}/rates/${encodeURIComponent(rate)}/provider`, { method: 'POST', body: {} });
export const myLimitPath = (org: string) => `${api(org)}/limits/me`;
export const historyPath = (org: string, n: number, filters: Record<string, string> = {}) => query(`${api(org)}/limits/history`, { days: n, ...filters });
export const personPath = (org: string, email: string, n: number) => query(`${api(org)}/limits/person`, { email, days: n });
export const subscriptionsPath = (org: string, n: number) => `${api(org)}/limits/subscriptions${days(n)}`;
export const modelsPath = (org: string, n: number) => `${api(org)}/models${days(n)}`;
export const noticePath = (org: string) => `${api(org)}/monitoring/notice`;
export const monitoringPath = (org: string) => `${api(org)}/monitoring/settings`;
/** Every record of a module the page needs at once (the module API's largest page). */
export const listPath = (org: string, module: string) => `${moduleApi(org, module)}?pageSize=100`;

export const callPath = (org: string, id: string) => `${api(org)}/calls/${encodeURIComponent(id)}`;
export const readCalls = (org: string, values: Record<string, string | number>, signal?: AbortSignal) =>
  request<Page<CallRow>>(query(`${api(org)}/calls`, values), { signal });

const prompts = (org: string) => `${api(org)}/prompts`;
export const promptPath = (org: string, id: string, part = '') => `${prompts(org)}/${encodeURIComponent(id)}${part}`;
export const promptDays = (org: string, id: string, n: number, part = '') => `${promptPath(org, id, part)}${days(n)}`;
export const readPrompts = (org: string, values: Record<string, string | number>, signal?: AbortSignal) =>
  request<PromptPage>(query(prompts(org), values), { signal });
/** A change to a prompt: `reset`, `archive`, `duplicate`, `restore`, `review`, `events`, `share`. */
export const promptAction = <T = PortalRecord>(org: string, id: string, action: string, body: Record<string, unknown> = {}) =>
  request<T>(promptPath(org, id, `/${action}`), { method: 'POST', body });
export const sharesPath = (org: string, id: string) => query(`${api(org)}/links`, { kind: 'prompt', subject: id });
export const closeShare = (org: string, id: string) => request<Share>(`${api(org)}/links/${encodeURIComponent(id)}/revoke`, { method: 'POST' });

export const switchFeature = (org: string, id: string, enabled: boolean) =>
  request<PortalRecord>(`${api(org)}/features/${encodeURIComponent(id)}/switch`, { method: 'POST', body: { enabled } });

export type TargetBody = { scope: Scope; target: string; limitUsd?: number | null; limitTokens?: number | null; unlimited?: boolean; blocked?: boolean; amountUsd?: number; note?: string };
export const setLimit = (org: string, body: TargetBody) => request<Allowance>(`${limitsPath(org)}/set`, { method: 'POST', body });
export const giveExtra = (org: string, body: TargetBody) => request<Allowance>(`${limitsPath(org)}/extra`, { method: 'POST', body });
export const blockLimit = (org: string, body: TargetBody) => request<Allowance>(`${limitsPath(org)}/block`, { method: 'POST', body });
export const resetLimit = (org: string, body: TargetBody) => request<Allowance>(`${limitsPath(org)}/reset`, { method: 'POST', body });

export const setBudget = (org: string, body: { limitUsd: number | null; warnPercent: number }) => request<Budget>(`${limitsPath(org)}/budget`, { method: 'POST', body });

export const askForMore = (org: string, body: { amountUsd: number; reason: string; scope?: Scope; target?: string; app?: string }) =>
  request<PortalRecord>(`${api(org)}/limit-requests`, { method: 'POST', body });
export const decideRequest = (org: string, id: string, body: { approve: boolean; amountUsd?: number; mode?: 'this-period' | 'always'; note: string }) =>
  request<{ request: PortalRecord; allowance: Allowance; stillStopped: boolean }>(`${api(org)}/limit-requests/${encodeURIComponent(id)}/decide`, { method: 'POST', body });

export const saveRecord = (org: string, module: string, values: Record<string, unknown>, base?: PortalRecord | null) =>
  base
    ? request<PortalRecord>(recordApi(org, module, base.id), { method: 'PUT', body: { values: { ...base.values, ...values }, version: base.version } })
    : request<PortalRecord>(moduleApi(org, module), { method: 'POST', body: { values } });

export const deleteRecord = (org: string, module: string, id: string) => request<unknown>(recordApi(org, module, id), { method: 'DELETE' });
/** The latest runs of one flow. */
export const runsPath = (org: string, flow: string) => query(moduleApi(org, 'flow-runs'), { pageSize: 25, 'f.flow': flow });

export const saveGraph = (org: string, id: string, graph: FlowGraph, trigger?: string) =>
  request<{ flow: PortalRecord; issues: FlowIssue[] }>(`${api(org)}/flows/${encodeURIComponent(id)}/graph`, { method: 'POST', body: { graph, trigger } });
export const setFlowStatus = (org: string, id: string, status: 'draft' | 'active' | 'paused') =>
  request<PortalRecord>(`${api(org)}/flows/${encodeURIComponent(id)}/status`, { method: 'POST', body: { status } });
export type TestInput = { contactName: string; contactEmail: string; contactPhone: string; text: string; subject: string; replies: string[] };
export const testFlow = (org: string, id: string, body: TestInput) =>
  request<{ run: TestRun; record: PortalRecord }>(`${api(org)}/flows/${encodeURIComponent(id)}/test`, { method: 'POST', body });
/** Starts a flow for one contact, for real. */
export const runFlow = (org: string, id: string, body: { contactEmail?: string; contactPhone?: string; contactName: string; text: string }) =>
  request<PortalRecord>(`${api(org)}/flows/${encodeURIComponent(id)}/run`, { method: 'POST', body });
export const cancelRun = (org: string, id: string) => request<PortalRecord>(`${api(org)}/runs/${encodeURIComponent(id)}/cancel`, { method: 'POST', body: {} });
export const getFlow = (org: string, id: string) => request<PortalRecord>(recordApi(org, 'flows', id));

export const saveMonitoring = (org: string, body: Record<string, unknown>) => request<MonitoringView>(monitoringPath(org), { method: 'PUT', body });

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
