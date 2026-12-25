/** The assistant's API (`/api/o/:org/assistant/...`) and the shapes it answers with. */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';
import { query, type Day, type Group, type Totals } from './api.ts';

export type Outcome = 'thinking' | 'answered' | 'unsure' | 'unresolved' | 'off-topic' | 'blocked' | 'stopped' | 'failed';
export type Source = { id: string; title: string };
export type UsedTool = { name: string; label: string; ok: boolean; note: string };
/** A file that was sent along; `cut`: only its first part was read. */
export type SentFile = { name: string; kind: 'picture' | 'text' | 'records'; cut: boolean };

/** What a person and a manager both see of one question. */
type MessageBase = {
  id: string;
  chat: string;
  status: Outcome;
  sources: Source[];
  tools: UsedTool[];
  flags: string[];
  confidence: number;
  tokens: number;
  model: string;
  askedAt: string;
  answeredAt: string | null;
  tookMs: number;
  rating: number;
  review: string;
};
export type Message = MessageBase & { question: string; answer: string; doubt: string; remembered: string[]; comment: string; shared: boolean; files: SentFile[] };
/** Another person's question as managers see it: the words are null where they may not be read. */
export type LoggedMessage = MessageBase & { person: string; readable: boolean; question: string | null; answer: string | null; doubt: string | null; comment: string | null; reviewNote: string };

export type Chat = { id: string; title: string; createdAt: string; updatedAt: string };
export type Action = {
  id: string; chat: string; message: string; label: string; summary: string; details: Array<{ label: string; value: string }>;
  status: 'pending' | 'running' | 'done' | 'failed' | 'refused' | 'expired' | 'undone'; result: string; canUndo: boolean;
};
export type ChatHandover = { id: string; need: string; status: string; answer: string | null; answeredBy: string | null; answeredAt: string | null; withChat: boolean; at: string };
export type ChatDetail = { chat: Chat; messages: Message[]; actions: Action[]; handovers: ChatHandover[] };
export type ToolInfo = { id: string; label: string; about: string; changes: boolean };
export type FeatureKey = 'knowledge' | 'history' | 'memory' | 'changes' | 'undo' | 'handover' | 'alerts' | 'files' | 'help' | 'checking';
export type Start = {
  name: string; greeting: string; features: Record<FeatureKey, boolean>; shut: string | null; noChanges: string | null; readTexts: boolean; keepDays: number; perDay: number;
  tools: ToolInfo[]; waiting: number;
};
export type Waiting = { id: string; level: 'info' | 'warning'; text: string; section: string };
export type Fact = { id: string; text: string; noted: boolean; at: string };

export type Article = {
  id: string; title: string; body: string; topic: string; tags: string[]; status: 'draft' | 'published' | 'archived'; audience: string[]; used: number; version: number;
  createdAt: string; updatedAt: string; by: string;
};
export type ArticleVersion = { id: string; version: number; title: string; body: string; by: string; at: string };
export type ArticleDetail = { article: Article; versions: ArticleVersion[] };
export type Page<T> = { items: T[]; total: number; page: number; pageSize: number };
export type Counts = { counts: Record<string, number> };

export type RolePolicy = { enabled: boolean; changes: boolean; perMinute: number; perDay: number; instructions: string; blocked: string[] };
export type GuardRules = { strict: boolean; blockClaims: boolean; blockLinks: boolean; leaveOut: boolean; phrases: string[]; suspend: boolean; suspendAfter: number; suspendWindowMinutes: number; suspendHours: number };
export type Settings = {
  name: string; greeting: string; instructions: string; stopped: boolean; stopReason: string; changesStopped: boolean; changesReason: string; features: Record<FeatureKey, boolean>;
  context: { notes: boolean; person: boolean; guide: boolean; passages: number; maxChars: number }; guard: GuardRules; managers: RolePolicy; members: RolePolicy;
  readTexts: boolean; keepDays: number; earlier: number; rounds: number; maxTokens: number; unsureBelow: number; version: number;
};
export type Rule = { id: string; label: string; effect: 'always' | 'blocks' | 'flags' | 'off' };
export type SettingsView = { settings: Settings; rules: Rule[] };
export type PromptInfo = { key: string; name: string; model: string };
export type Models = { answer: PromptInfo; rules: PromptInfo; check: PromptInfo };
export type Note = { id: string; title: string; body: string; enabled: boolean; priority: number; audience: string[]; startsAt: string | null; endsAt: string | null; used: number; at: string; by: string };
export type PreviewPart = { key: string; label: string; text: string; leftOut: string; chars: number };
export type Preview = { parts: PreviewPart[]; chars: number; tokens: number };
export type GuardResult = { stops: boolean; findings: Array<{ rule: string; label: string; blocks: boolean }> };

type Allowed = { on: boolean; why: string | null };
export type ToolRow = ToolInfo & { managersOnly: boolean; managers: Allowed; members: Allowed };
export type PersonRule = { access: string; perMinute: number | null; perDay: number | null; instructions: string; note: string; allow: string[]; block: string[]; endsAt: string | null };
export type PersonRow = {
  email: string; name: string; role: string; today: number; perMinute: number; perDay: number; shut: string | null; noChanges: string | null; suspended: boolean; rule: PersonRule | null;
};

export type Ranked = { key: string; count: number; failed: number };
export type Report = {
  rangeDays: number;
  totals: {
    questions: number; people: number; chats: number; answeredShare: number; missing: number; blocked: number; tokens: number; averageMs: number; liked: number; disliked: number;
    unusedArticles: number;
  };
  outcomes: Array<{ key: Outcome; count: number }>;
  daily: Array<{ date: string; questions: number; answered: number }>;
  byPerson: Ranked[];
  byTool: Ranked[];
  byArticle: Ranked[];
};
export type Cost = { rangeDays: number; totals: Totals; everything: Totals; daily: Day[]; byModel: Group[]; byPerson: Group[]; byStep: Group[]; unpricedModels: string[] };
export type ChatRow = { id: string; person: string; createdAt: string; updatedAt: string; questions: number; tokens: number; last: Outcome | null; live: boolean };
export type OpenedChat = { person: string; createdAt: string; messages: LoggedMessage[] };
export type AuditRow = {
  id: string; seq: number; at: string; kind: string; person: string; role: string; note: string; tool: string; chat: string; message: string; level: 'info' | 'warning' | 'serious';
  violation: string; intact: boolean;
};
export type Verified = { checked: number; intact: boolean; broken: number[]; brokenCount: number };

/** A page of some portal, with its full address. */
export type HelpPage = { portal: string; portalName: string; label: string; about: string; url: string };
export type HelpAnswer = { answer: string; note: string | null; closed: string | null; pages: HelpPage[]; articles: Source[] };

/** A path of the assistant; `values` become its query, blanks left out. */
export const assistantPath = (org: string, part: string, values?: Record<string, string | number>) => {
  const path = `${orgApi(org)}/assistant/${part}`;
  return values ? query(path, values) : path;
};
const at = (id: string) => encodeURIComponent(id);
/** Something sent to the assistant's API. */
const send = <T>(org: string, part: string, method: 'POST' | 'PUT' | 'DELETE', body?: unknown) => request<T>(assistantPath(org, part), { method, body });

export const ask = (org: string, question: string, chat: string | null, files: string[] = []) => send<Message>(org, 'questions', 'POST', { question, chat: chat ?? '', files });
export const findTheWay = (org: string, question: string) => send<HelpAnswer>(org, 'help', 'POST', { question });
export const stopAnswer = (org: string, id: string) => send<Message>(org, `questions/${at(id)}/stop`, 'POST', {});
export const rateAnswer = (org: string, id: string, rating: number, comment: string) => send<Message>(org, `questions/${at(id)}/rate`, 'POST', { rating, comment });
export const decideAction = (org: string, id: string, approve: boolean) => send<Action>(org, `actions/${at(id)}/decide`, 'POST', { approve });
export const undoAction = (org: string, id: string) => send<Action>(org, `actions/${at(id)}/undo`, 'POST', {});
export const renameChat = (org: string, id: string, title: string) => send<Chat>(org, `chats/${at(id)}/rename`, 'POST', { title });
export const deleteChats = (org: string, id?: string) => send<unknown>(org, id ? `chats/${at(id)}` : 'chats', 'DELETE');
export const remember = (org: string, text: string) => send<Fact>(org, 'memory', 'POST', { text });
export const forget = (org: string, id?: string) => send<unknown>(org, id ? `memory/${at(id)}` : 'memory', 'DELETE');
export const handOver = (org: string, body: { chat: string; need: string; withChat: boolean }) => send<PortalRecord>(org, 'handovers', 'POST', body);
export const answerHandover = (org: string, id: string, answer: string) => send<PortalRecord>(org, `handovers/${at(id)}/answer`, 'POST', { answer });
export const closeHandover = (org: string, id: string) => send<PortalRecord>(org, `handovers/${at(id)}/close`, 'POST', {});
export const dismissAlert = (org: string, id: string) => send<{ items: Waiting[] }>(org, `alerts/${at(id)}/dismiss`, 'POST', {});

export type ArticleBody = Pick<Article, 'title' | 'body' | 'topic' | 'tags' | 'status' | 'audience' | 'version'>;
export const saveArticle = (org: string, id: string | null, body: ArticleBody) => (id ? send<Article>(org, `articles/${at(id)}`, 'PUT', body) : send<Article>(org, 'articles', 'POST', body));
export const restoreArticle = (org: string, id: string, version: number) => send<Article>(org, `articles/${at(id)}/restore`, 'POST', { version });
export const deleteArticle = (org: string, id: string) => send<unknown>(org, `articles/${at(id)}`, 'DELETE');

export const saveSettings = (org: string, changes: Record<string, unknown>, version: number) => send<SettingsView>(org, 'settings', 'PUT', { changes, version });
export const stopAssistant = (org: string, what: 'all' | 'changes', on: boolean, why: string) => send<SettingsView>(org, 'stop', 'POST', { what, on, why });
export const saveModels = (org: string, body: { answer: string; check: string }) => send<Models>(org, 'models', 'PUT', body);
export type NoteBody = Pick<Note, 'title' | 'body' | 'enabled' | 'priority' | 'audience' | 'startsAt' | 'endsAt'>;
export const saveNote = (org: string, id: string | null, body: NoteBody) => (id ? send<Note>(org, `notes/${at(id)}`, 'PUT', body) : send<Note>(org, 'notes', 'POST', body));
export const deleteNote = (org: string, id: string) => send<unknown>(org, `notes/${at(id)}`, 'DELETE');
export const previewPrompt = (org: string, body: { role: string; question: string; portals: string[] }) => send<Preview>(org, 'preview', 'POST', body);
export const testGuard = (org: string, text: string, manager: boolean) => send<GuardResult>(org, 'guard/test', 'POST', { text, manager });
export const savePerson = (org: string, email: string, rule: PersonRule) => send<PersonRule>(org, `people/${at(email)}`, 'PUT', rule);
export const liftSuspension = (org: string, email: string) => send<unknown>(org, `people/${at(email)}/lift`, 'POST', {});
export const reviewFeedback = (org: string, id: string, review: string, note: string) => send<LoggedMessage>(org, `feedback/${at(id)}`, 'POST', { review, note });
