/** The Agents API (server/src/routes.rs), as the pages use it. */
import { orgApi, request, withQuery, type FlowGraph, type FlowIssue, type FlowNode, type PortalRecord, type TableQuery } from '@dashapp/platform-ui';

/** The version of a bot its customers talk with; null when it never went live. */
export type Published = { version: number; at: string | null } | null;
export type Bot = PortalRecord & { stats: { runs: number; active: number; failed: number; lastAt: string | null }; issues: number; published: Published };
/** A bot as people work on it: `draft` says since when and by whom it has changes its customers do not see yet. */
export type BotDetail = { bot: PortalRecord; graph: FlowGraph; issues: FlowIssue[]; published: Published; draft: { at: string; by: string } | null };
export type LinkedBot = { id: string; name: string; status: string; testMode: boolean; keywords: string[] };
export type BusinessNumber = PortalRecord & { bots: LinkedBot[]; chats: number };

export type Chat = {
  id: string; number: string; phone: string; name: string; lastInAt: string | null; lastAt: string | null; lastText: string; lastBy: string;
  quiet: boolean; quietUntil: string | null; quietWhy: string; quietBy: string; waiting: boolean; waitingSince: string | null; waitingWhy: string; freeTextUntil: string | null;
};
export type ChatPage = { items: Chat[]; total: number; counts: Record<string, number> };
/** A chat that waits for a person, as the bell shows it; `new` until this person has seen it. */
export type WaitingChat = { id: string; name: string; phone: string; why: string; since: string; note: string; new: boolean };
export type WaitingChats = { items: WaitingChat[]; total: number; new: number };
export type Choice = { id: string; title: string; description?: string };
export type Line = {
  seq: number; at: string; by: 'contact' | 'bot' | 'person' | 'system' | 'note'; who: string; kind: string; text: string; choices: Choice[];
  mediaUrl: string; mediaType: string; run: string; status: string; error: string;
};
export type Run = {
  id: string; chat: string; number: string; phone: string; name: string; bot: string; botName: string; test: boolean; startedBy: string; starter: string;
  status: string; steps: number; result: string; error: string; startedAt: string; updatedAt: string | null; endedAt: string | null; dueAt: string | null;
};
export type ChatDetail = {
  chat: Chat;
  contact: { id: string; name: string; tags: string[]; optedOut: boolean; notes: string } | null;
  /** Why nobody may write to the person now; '' when a person may. */
  refused: string;
  quietHours: number;
  runs: Run[];
  lines: Line[];
  more: boolean;
};
export type RunDetail = { run: Run; answers: Array<{ name: string; value: string }>; lines: Line[] };
/** Conversations counted by how they ended; `rate` is the share (percent) of the ended ones that did what the bot is for. */
export type Ends = {
  started: number; completed: number; handover: number; abandoned: number; failed: number; stopped: number; active: number;
  rate: number | null; avgSeconds: number | null; avgSteps: number | null;
};
export type BotReport = {
  from: string;
  to: string;
  totals: Ends & { people: number; chats: number };
  days: Array<Ends & { date: string }>;
  bots: Array<Ends & { id: string; name: string; people: number }>;
  ai: { calls: number; failed: number; avgMs: number | null; tokens: number };
  /** Only for one bot: how many people reached each step, and how many conversations were lost there. */
  steps: Array<{ node: FlowNode; people: number; runs: number; left: number }> | null;
};
export type Page<T> = { items: T[]; total: number; counts?: Record<string, number> };
export type LogRow = {
  id: string; at: string; type: string; note: string; bot: string; botName: string; number: string; phone: string; name: string; chat: string; run: string; by: string;
};
export type ToolCall = { id: string; at: string; tool: string; reason: string | null; args: Record<string, unknown>; outcome: string };
export type BotSettings = { stopWords: string[]; startWords: string[]; stopText: string; startText: string; takeoverHours: number; version: number };
export type TestRun = {
  status: 'completed' | 'waiting' | 'handover' | 'failed';
  steps: Array<{ node: string; kind: string; exit: string | null; notes: string[] }>;
  vars: Record<string, string>;
  error: string | null;
};
/** A WhatsApp template as Integrations tells it. */
export type Template = {
  id: string; name: string; templateId: string; language: string; category: string; status: string; reason: string; header: string; headerText: string; body: string;
  footer: string; buttons: string; variables: number; variableNames: string[]; connection: string; connectionName: string;
  /** It opens with a picture, video or document, whose address goes with it. */
  file: boolean;
  /** WhatsApp sends it. */
  sendable: boolean;
};
export type Reply = { text: string; template?: string; mediaUrl?: string; mediaType?: string; hours?: number };
export type Values = Record<string, unknown>;

const id = encodeURIComponent;
const bots = (org: string) => `${orgApi(org)}/bots`;
const bot = (org: string, b: string) => `${bots(org)}/${id(b)}`;

export const paths = {
  bots,
  bot,
  numbers: (org: string) => `${orgApi(org)}/numbers`,
  templates: (org: string) => `${orgApi(org)}/templates`,
  chats: (org: string, q: Record<string, string>) => withQuery(`${orgApi(org)}/chats`, query(q)),
  chat: (org: string, c: string) => `${orgApi(org)}/chats/${id(c)}`,
  waiting: (org: string) => `${orgApi(org)}/waiting-chats`,
  report: (org: string, q: Record<string, string>) => withQuery(`${orgApi(org)}/report`, query(q)),
  runs: (org: string, q: Record<string, string>) => withQuery(`${orgApi(org)}/runs`, query(q)),
  run: (org: string, r: string) => `${orgApi(org)}/runs/${id(r)}`,
  settings: (org: string) => `${orgApi(org)}/bot-settings`,
};

/** A query string without the empty values. */
export function query(q: Record<string, string>): string {
  return new URLSearchParams(Object.entries(q).filter(([, v]) => v !== '')).toString();
}

/** What a server table asks: its search, its page and the filters above it. */
export const tableQuery = (t: TableQuery, more: Record<string, string>): Record<string, string> => ({ ...more, q: t.search, page: String(t.page), pageSize: String(t.pageSize) });

const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });

export const createBot = (org: string, values: Values) => post<PortalRecord>(bots(org), { values });
export const saveBot = (org: string, b: string, body: { version: number; values: Values; graph: FlowGraph }) => request<BotDetail>(bot(org, b), { method: 'PUT', body });
export const checkBot = (org: string, values: Values, graph: FlowGraph, signal: AbortSignal) =>
  request<{ issues: FlowIssue[] }>(`${bots(org)}/check`, { method: 'POST', body: { values, graph }, signal });
export const setBotStatus = (org: string, b: string, status: string) => post<PortalRecord>(`${bot(org, b)}/status`, { status });
/** Gives the unpublished changes to the customers, or throws them away. */
export const publishBot = (org: string, b: string, version: number) => post<BotDetail>(`${bot(org, b)}/publish`, { version });
export const discardChanges = (org: string, b: string, version: number) => post<BotDetail>(`${bot(org, b)}/discard`, { version });
export const duplicateBot = (org: string, b: string) => post<PortalRecord>(`${bot(org, b)}/duplicate`);
export const deleteBot = (org: string, b: string) => request<null>(bot(org, b), { method: 'DELETE' });
export const testBot = (org: string, b: string, graph: FlowGraph, input: { name: string; phone: string; text: string; replies: string[] }) =>
  post<TestRun>(`${bot(org, b)}/test`, { graph, input });
export const startBot = (org: string, b: string, input: { phone: string; number: string; name: string }) => post<{ chat: string }>(`${bot(org, b)}/start`, input);
export const linkNumber = (org: string, n: string, input: { bots: string[]; defaultBot: string | null }) =>
  request<BusinessNumber>(`${orgApi(org)}/numbers/${id(n)}`, { method: 'PUT', body: input });
export const replyInChat = (org: string, c: string, reply: Reply) => post<ChatDetail>(`${paths.chat(org, c)}/reply`, reply);
export const pauseChat = (org: string, c: string, hours: number) => post<ChatDetail>(`${paths.chat(org, c)}/pause`, { hours });
export const releaseChat = (org: string, c: string) => post<ChatDetail>(`${paths.chat(org, c)}/release`);
/** This person has seen the chats that waited until then. */
export const markSeen = (org: string, seenAt: string) => request<WaitingChats>(paths.waiting(org), { method: 'PUT', body: { seenAt } });
export const olderLines = (org: string, c: string, before: number) => request<ChatDetail>(`${paths.chat(org, c)}?before=${before}`);
export const listRuns = (org: string, q: Record<string, string>, signal: AbortSignal) => request<Page<Run>>(paths.runs(org, q), { signal });
export const cancelRun = (org: string, r: string) => post<RunDetail>(`${paths.run(org, r)}/cancel`);
export const listLog = (org: string, q: Record<string, string>, signal: AbortSignal) => request<Page<LogRow>>(withQuery(`${orgApi(org)}/log`, query(q)), { signal });
export const listToolCalls = (org: string, q: Record<string, string>, signal: AbortSignal) => request<Page<ToolCall>>(withQuery(`${orgApi(org)}/tool-log`, query(q)), { signal });
export const saveSettings = (org: string, settings: BotSettings) => request<BotSettings>(paths.settings(org), { method: 'PUT', body: settings });
