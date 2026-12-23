/** The Intel API (`/api/o/:org/intel/…`): what it answers, and the calls that change something. */
import { orgApi, request, type Job, withQuery } from '@dashapp/platform-ui';

export type Depth = 'quick' | 'thorough';
export type AiState = 'unknown' | 'ok' | 'connect' | 'off' | 'limit' | 'offline' | 'slow' | 'failed';
export type Ai = { state: AiState; message: string; at: number | null };

/** One record an answer read: `n` is the number its citations use. */
export type Source = {
  n: number;
  cited: boolean;
  id: string;
  portal: string;
  portalName: string;
  module: string;
  /** "Deal", "Ticket", "Note". */
  kind: string;
  record: string;
  title: string;
  snippet: string;
  at: number;
  /** Its text reads like orders to an AI. */
  flagged: boolean;
};

export type MessageStatus = 'thinking' | 'answered' | 'no-match' | 'failed' | 'stopped';
export type Message = {
  id: string;
  chat: string;
  question: string;
  depth: Depth;
  portals: string[];
  status: MessageStatus;
  /** Why the answer is no longer shown: a quoted record cannot be opened any more, or was deleted. */
  hidden: '' | 'access' | 'deleted';
  claims: Array<{ text: string; refs: number[] }>;
  followUps: string[];
  sources: Source[];
  /** Statements without a source, thrown away. */
  dropped: number;
  /** Suspicious records left out. */
  leftOut: number;
  model: string;
  tokens: number;
  seconds: number;
  errorKind: string;
  error: string;
  /** Files given with the question; each opens like a record. */
  files: Array<{ name: string; record: string }>;
  askedAt: number;
  saved: boolean;
  rating: '' | 'helpful' | 'not-helpful';
};

export type Chat = { id: string; title: string; pinned: boolean; archived: boolean; createdAt: number; updatedAt: number };
export type OpenChat = Chat & { messages: Message[] };

export type Home = {
  assistantName: string;
  depth: Depth;
  suggestions: string[];
  ai: Ai;
  integrationsUrl: string;
  sources: Array<{ id: string; name: string; records: number }>;
  records: number;
  manager: boolean;
  mayAsk: boolean;
  /** May the person write notes for everyone without somebody's approval? */
  mayPublish: boolean;
  /** Questions the person may still ask today; null without a limit. */
  leftToday: number | null;
};

export type Found = { total: number; results: Array<Omit<Source, 'n' | 'cited'>>; sources: Array<{ id: string; name: string; count: number }> };

export type RecordRow = { id: string; portal: string; portalName: string; module: string; kind: string; record: string; title: string; at: number; flagged: boolean };
export type RecordPage = { total: number; page: number; pageSize: number; items: RecordRow[] };
export type KnownRecord = RecordRow & { url: string; fields: Array<{ label: string; text: string }> };
/** Enough to open a record as Intel knows it. */
export type RecordAt = Pick<RecordRow, 'portal' | 'module' | 'record' | 'title'>;

export type SourceModule = { id: string; name: string; records: number; own: boolean; lastEventAt: number | null };
export type PortalSource = {
  id: string;
  name: string;
  on: boolean;
  url: string;
  records: number;
  modules: SourceModule[];
  leftOut: string[];
  lastEventAt: number | null;
  lastSnapshotAt: number | null;
};
export type SourceList = { sources: PortalSource[]; events: boolean; askedAt: number | null; manager: boolean };
export type Health = { events: 'ok' | 'down' | 'off'; ai: Ai; lastEventAt: number | null; records: number; passages: number; suspicious: number; outdated: number };

export type Settings = {
  assistantName: string;
  instructions: string;
  suggestions: string[];
  depth: Depth;
  leaveOutSuspicious: boolean;
  membersAsk: boolean;
  memberPortals: string[];
  dailyQuestions: number;
  sourcesOff: string[];
  membersPublish: boolean;
  version: number;
};

export type Visibility = 'everyone' | 'admins' | 'me';
export type NoteInput = { title: string; body: string; folder: string; tags: string[]; visibility: Visibility; version: number };
export type Note = NoteInput & { id: string; by: string; updatedBy: string; updatedAt: number; deletedAt: number | null; mayChange: boolean };
export type NoteList = { items: Note[]; folders: string[]; tags: string[]; mayPublish: boolean };

export type SuggestionStatus = 'waiting' | 'approved' | 'declined' | 'withdrawn' | 'expired';
/** A note somebody wants in the library, or other words for one, that a second person decides. */
export type Suggestion = {
  id: string;
  /** The note it changes, or the one it became; empty for a new one that waits. */
  note: string;
  title: string;
  body: string;
  folder: string;
  tags: string[];
  visibility: Visibility;
  /** The text of the note when it was suggested. */
  was: string;
  why: string;
  by: string;
  at: number;
  expiresAt: number;
  status: SuggestionStatus;
  decidedBy: string;
  decidedAt: number | null;
  reason: string;
  mayDecide: boolean;
  mayWithdraw: boolean;
};
export type SuggestionList = { items: Suggestion[]; waiting: number; manager: boolean };

export type AuditLine = { seq: number; at: number; by: string; action: string; detail: string };
export type AuditPage = { total: number; page: number; pageSize: number; items: AuditLine[] };
export type AuditCheck = { ok: boolean; lines: number; brokenAt: number | null };

/** A prompt of this portal as the organization has it (the engine's `/ai/prompts`). */
export type Prompt = { key: string; name: string; description: string; content: string; model: string | null; enabled: boolean; version: number };

/** Intel's use of the AI (the engine's `/ai/settings`): on or off, and its limits. */
export type AiUse = { enabled: boolean; version: number };

const id = encodeURIComponent;
/** `path` with the values that are not empty as its query. */
const withValues = (path: string, values: Record<string, string>) =>
  withQuery(path, new URLSearchParams(Object.entries(values).filter(([, v]) => v !== '')).toString());

export const intelApi = (org: string) => `${orgApi(org)}/intel`;
export const homePath = (org: string) => `${intelApi(org)}/home`;
export const chatsPath = (org: string, q: string, archived: boolean) => withValues(`${intelApi(org)}/chats`, { q, archived: archived ? 'true' : '' });
export const chatPath = (org: string, chat: string) => `${intelApi(org)}/chats/${id(chat)}`;
export const searchPath = (org: string, q: string, portals: string[]) => withValues(`${intelApi(org)}/search`, { q, portals: portals.join(',') });
export const savedPath = (org: string, q: string) => withValues(`${intelApi(org)}/saved`, { q });
export const recordsPath = (org: string, query: Record<string, string>) => withValues(`${intelApi(org)}/records`, query);
export const recordPath = (org: string, at: RecordAt) => `${intelApi(org)}/records/${id(at.portal)}/${id(at.module)}/${id(at.record)}`;
export const sourcesPath = (org: string) => `${intelApi(org)}/sources`;
export const healthPath = (org: string) => `${intelApi(org)}/health`;
export const settingsPath = (org: string) => `${intelApi(org)}/settings`;
export const notesPath = (org: string, query: Record<string, string>) => withValues(`${intelApi(org)}/notes`, query);
export const notePath = (org: string, note: string) => `${intelApi(org)}/notes/${id(note)}`;
export const suggestionsPath = (org: string, status: string) => withValues(`${intelApi(org)}/suggestions`, { status });
export const auditPath = (org: string, query: Record<string, string>) => withValues(`${intelApi(org)}/audit`, query);
export const aiUsePath = (org: string) => `${orgApi(org)}/ai/settings`;
export const promptPath = (org: string, key: string) => `${orgApi(org)}/ai/prompts/${id(key)}`;

const messagePath = (org: string, message: string) => `${intelApi(org)}/messages/${id(message)}`;

export type FileInput = { name: string; text: string };
export type Ask = { question: string; chat?: string; depth: Depth; portals: string[]; files: FileInput[] };
export const ask = (org: string, body: Ask) => request<Message>(`${intelApi(org)}/ask`, { method: 'POST', body });
/** Asks again, with other words (`question`, which drops what came after) or another depth. */
export const askAgain = (org: string, message: string, body: { question?: string; depth?: Depth }) =>
  request<Message>(messagePath(org, message), { method: 'PUT', body });
export const stop = (org: string, message: string) => request<Message>(`${messagePath(org, message)}/stop`, { method: 'POST', body: {} });
export const save = (org: string, message: string, saved: boolean) => request<Message>(`${messagePath(org, message)}/save`, { method: 'POST', body: { saved } });
export const rate = (org: string, message: string, rating: Message['rating']) => request<Message>(`${messagePath(org, message)}/rate`, { method: 'POST', body: { rating } });

export const changeChat = (org: string, chat: string, body: Partial<Pick<Chat, 'title' | 'pinned' | 'archived'>>) => request<Chat>(chatPath(org, chat), { method: 'PUT', body });
export const deleteChat = (org: string, chat: string) => request<unknown>(chatPath(org, chat), { method: 'DELETE' });

export const switchSource = (org: string, portal: string, on: boolean) => request<unknown>(`${sourcesPath(org)}/${id(portal)}`, { method: 'PUT', body: { on } });
export const askPortals = (org: string) => request<{ askedAt: number }>(`${sourcesPath(org)}/ask`, { method: 'POST', body: {} });
export const rebuildIndex = (org: string) => request<Job>(`${sourcesPath(org)}/rebuild`, { method: 'POST', body: {} });
export const checkAi = (org: string) => request<Ai>(`${intelApi(org)}/ai/check`, { method: 'POST', body: {} });
export const saveSettings = (org: string, body: Settings) => request<Settings>(settingsPath(org), { method: 'PUT', body });
export const savePrompt = (org: string, p: Prompt, model: string) =>
  request<Prompt>(promptPath(org, p.key), { method: 'PUT', body: { content: p.content, model, enabled: p.enabled, version: p.version } });

export const saveAiUse = (org: string, use: AiUse) => request<AiUse>(aiUsePath(org), { method: 'PUT', body: use });

export const saveNote = (org: string, note: string | null, body: NoteInput) =>
  request<Note>(note ? notePath(org, note) : `${intelApi(org)}/notes`, { method: note ? 'PUT' : 'POST', body });
export const deleteNote = (org: string, note: string) => request<unknown>(notePath(org, note), { method: 'DELETE' });
export const restoreNote = (org: string, note: string) => request<Note>(`${notePath(org, note)}/restore`, { method: 'POST', body: {} });

export const suggestNote = (org: string, body: { id?: string; note: NoteInput; why: string }) => request<Suggestion>(suggestionsPath(org, ''), { method: 'POST', body });
export const decideSuggestion = (org: string, suggestion: string, body: { approve: boolean; reason: string }) =>
  request<Suggestion>(`${suggestionsPath(org, '')}/${id(suggestion)}/decide`, { method: 'POST', body });
export const withdrawSuggestion = (org: string, suggestion: string) => request<Suggestion>(`${suggestionsPath(org, '')}/${id(suggestion)}/withdraw`, { method: 'POST', body: {} });
export const checkAudit = (org: string) => request<AuditCheck>(`${intelApi(org)}/audit/check`);

export type OutsideKind = 'gmail' | 'slack' | 'github-issues' | 'github-readme' | 'mcp';
export type OutsideStatus = 'idle' | 'waiting' | 'syncing' | 'done' | 'failed';
export type OutsideRun = { at: number; count: number; error: string; seconds: number };
export type OutsideSource = {
  id: string; kind: OutsideKind; name: string; connection: string; target: string; arguments: string; everyHours: number; shared: 'admins' | 'everyone';
  on: boolean; status: OutsideStatus; error: string; startedAt: number; doneAt: number; count: number; runs: OutsideRun[]; createdBy: string;
};
export type OutsideList = { sources: OutsideSource[]; kinds: Array<{ id: OutsideKind; label: string; hint: string }>; events: boolean };
export type OutsideInput = Pick<OutsideSource, 'kind' | 'name' | 'connection' | 'target' | 'arguments' | 'everyHours' | 'shared'>;
export type Channels = { channels: Array<{ id: string; name: string }>; team: string };

export const outsidePath = (org: string) => `${intelApi(org)}/outside`;
export const channelsPath = (org: string, connection: string) => withValues(`${outsidePath(org)}/channels`, { connection });
export const saveOutside = (org: string, source: string | null, body: OutsideInput) =>
  request<OutsideSource>(source ? `${outsidePath(org)}/${id(source)}` : outsidePath(org), { method: source ? 'PUT' : 'POST', body });
export const deleteOutside = (org: string, source: string) => request<unknown>(`${outsidePath(org)}/${id(source)}`, { method: 'DELETE' });
export const switchOutside = (org: string, source: string, on: boolean) => request<OutsideSource>(`${outsidePath(org)}/${id(source)}/switch`, { method: 'PUT', body: { on } });
export const readOutside = (org: string, source: string) => request<OutsideSource>(`${outsidePath(org)}/${id(source)}/sync`, { method: 'POST', body: {} });
