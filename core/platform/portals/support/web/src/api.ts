/** The Support portal's own API (`/api/o/:org/support/...`), the module lists the pages read, and the answers' shapes. */
import { listQuery, moduleApi, orgApi, recordApi, request, withQuery, type FileValue, type PortalRecord, type RecordPage, type TableQuery, type TableSelection } from '@dashapp/platform-ui';

export const supportApi = (org: string) => `${orgApi(org)}/support`;
const id = (v: string) => encodeURIComponent(v);

/** A module's records (newest first unless `sort` says otherwise), filtered by `filters` and the search box. */
export const listPath = (org: string, module: string, filters: Record<string, string> = {}, q = '', sort?: { field: string; dir: 'asc' | 'desc' }) =>
  withQuery(moduleApi(org, module), listQuery({ q, filters, sort, pageSize: 100 }));
export type { RecordPage };

// ---- tables ----

/** What the server's tables take: the DataTable's query, and "most urgent first" for tickets. */
export const tableBody = (q: TableQuery, urgentFirst = false) => ({
  q: q.search, page: q.page, pageSize: q.pageSize, filters: q.filters, urgentFirst, ...(q.sort ? { sort: q.sort.field, dir: q.sort.dir } : {}),
});
export const tableRows = (org: string, module: string, body: ReturnType<typeof tableBody>, signal?: AbortSignal) =>
  request<{ items: PortalRecord[]; total: number }>(`${supportApi(org)}/table/${id(module)}`, { method: 'POST', body, signal });

// ---- urgent alerts ----

type AlertAnswer = { alert: PortalRecord };
const sosPath = (org: string) => `${supportApi(org)}/sos`;
export type UrgentInput = { name: string; phone: string; email: string; message: string; place: string; photos: FileValue[] };
export const raiseAlert = (org: string, body: UrgentInput) => request<AlertAnswer>(sosPath(org), { method: 'POST', body });
export const takeAlert = (org: string, alert: string) => request<AlertAnswer>(`${sosPath(org)}/${id(alert)}/acknowledge`, { method: 'POST', body: {} });
export const resolveAlert = (org: string, alert: string, resolution: string) =>
  request<AlertAnswer>(`${sosPath(org)}/${id(alert)}/resolve`, { method: 'POST', body: { resolution } });
export const alertToTicket = (org: string, alert: string) =>
  request<AlertAnswer & { ticket: PortalRecord }>(`${sosPath(org)}/${id(alert)}/ticket`, { method: 'POST', body: {} });

export type TicketChange = { status?: string; priority?: string; assignee?: string };
export type BulkAnswer = { changed: number; failed: Array<{ id: string; error: string }> };
const selectionBody = (selection: TableSelection<PortalRecord>, urgentFirst = false) => (selection.kind === 'rows'
  ? { ids: selection.ids }
  : { query: tableBody(selection.query, urgentFirst), ...(selection.kind === 'range' ? { from: selection.from, to: selection.to } : {}) });
/** Changes the tickets a table selection covers. */
export const changeTickets = (org: string, selection: TableSelection<PortalRecord>, change: TicketChange, urgentFirst = false) =>
  request<BulkAnswer>(`${supportApi(org)}/tickets/bulk`, { method: 'POST', body: { selection: selectionBody(selection, urgentFirst), change } });
export type RowsAction = 'ignore' | 'on' | 'off' | 'delete';
/** Does one thing to every row of another table's selection. */
export const actOnRows = (org: string, module: string, selection: TableSelection<PortalRecord>, action: RowsAction) =>
  request<BulkAnswer>(`${supportApi(org)}/table/${id(module)}/bulk`, { method: 'POST', body: { selection: selectionBody(selection), action } });

// ---- settings ----

export type Category = { key: string; label: string; active: boolean; sortOrder: number };
export type ChatDay = { open: boolean; from: string; to: string };
export type SupportSettings = {
  sla: { urgent: number; high: number; medium: number; low: number };
  /** Hours to resolve by priority, and the priorities without any promise. */
  promises: { urgent: number; high: number; medium: number; low: number; off: string[]; warnings: boolean; escalate: boolean };
  reopenDays: number;
  utcOffsetMinutes: number;
  customerWhatsapp: boolean;
  callbackAiCheck: boolean;
  publicHelp: boolean;
  helpExtras: string[];
  chatAi: boolean;
  chatWelcome: string;
  /** Emails of the colleagues new chats go to; with none, a chat waits for anyone. */
  chatAgents: string[];
  /** Seconds before AI steps in, minutes before a quiet chat closes; 0 is never. */
  chatAiAfter: number;
  chatIdleMinutes: number;
  chatTranscript: boolean;
  /** When people answer live chat, Monday first. */
  chatHours: { on: boolean; zone: string; days: ChatDay[]; offline: string };
  problem: { categories: Category[]; question: string; hint: string; minLength: number; screenshots: boolean; maxScreenshots: number };
  learning: {
    maxVideoMb: number;
    formats: string[];
    minSeconds: number;
    maxSeconds: number;
    vertical: boolean;
    thumbnail: boolean;
    description: boolean;
    comments: boolean;
    share: boolean;
    download: boolean;
    save: boolean;
    rating: boolean;
    insights: boolean;
  };
  canEdit: boolean;
};
export const settingsPath = (org: string) => `${supportApi(org)}/settings`;
export const saveSettings = (org: string, body: Record<string, unknown>) => request<SupportSettings>(settingsPath(org), { method: 'PUT', body });

// ---- tickets ----

export type SlaState = 'met' | 'late' | 'overdue' | 'due-soon' | 'on-track' | 'none';
export type TicketDetail = {
  ticket: PortalRecord;
  ticketNo: string;
  replies: PortalRecord[];
  sla: { state: SlaState; dueAt: string | null; firstResponseAt: string | null; hours: number };
  resolve: { state: SlaState; dueAt: string | null; hours: number | null };
  reopen: { days: number; deadline: string | null; expired: boolean };
};
export type NewTicket = {
  subject: string;
  /** The message in plain text, or with its formatting (the server then makes the plain text itself). */
  description?: string;
  descriptionHtml?: string;
  customer: string;
  email: string;
  phone: string;
  channel: string;
  category: string;
  priority: string;
  assignee: string;
  attachments?: FileValue[];
};
export const ticketPath = (org: string, ticket: string) => `${supportApi(org)}/tickets/${id(ticket)}`;
export const openTicket = (org: string, body: NewTicket) => request<{ ticket: PortalRecord }>(`${supportApi(org)}/tickets`, { method: 'POST', body });
export const replyToTicket = (org: string, ticket: string, body: { bodyHtml: string; role: 'agent' | 'note' | 'customer'; attachments: FileValue[] }) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/replies`, { method: 'POST', body });
export const setTicketStatus = (org: string, ticket: string, status: string) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/status`, { method: 'POST', body: { status } });
export const triageTicket = (org: string, ticket: string, body: { priority?: string; category?: string; assignee?: string }) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/triage`, { method: 'POST', body });
export const reopenTicket = (org: string, ticket: string, reason: string) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/reopen`, { method: 'POST', body: { reason } });
export const escalateTicket = (org: string, ticket: string, reason: string) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/escalate`, { method: 'POST', body: { reason } });
export const rateTicket = (org: string, ticket: string, body: { rating: number; comment: string }) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/feedback`, { method: 'POST', body });
/** Says which payment, refund or order a ticket is about; '' takes it off. */
export const linkPayment = (org: string, ticket: string, reference: string) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/payment`, { method: 'PUT', body: { reference } });
/** A reply AI wrote for the agent to change and send, with the help texts it is from. */
export type Draft = { reply: string; sources: Array<{ module: string; id: string; title: string }> };
export const draftReply = (org: string, ticket: string) => request<Draft>(`${ticketPath(org, ticket)}/draft`, { method: 'POST', body: {} });
/** Asks owners and admins for a yes, or takes the question back. */
export const askApproval = (org: string, ticket: string, body: { what: string; why: string; kind: string }) =>
  request<TicketDetail>(`${ticketPath(org, ticket)}/approval`, { method: 'POST', body });
export const takeBackApproval = (org: string, ticket: string) => request<TicketDetail>(`${ticketPath(org, ticket)}/approval`, { method: 'DELETE' });
export const ratingLink = (org: string, ticket: string) =>
  request<{ url: string }>(`${ticketPath(org, ticket)}/rating-link`, { method: 'POST', body: {} });
/** Emails a transcript (`path` is the ticket's or the chat's); the address it went to. */
export const emailTranscript = (path: string, to: string) => request<{ to: string }>(`${path}/transcript/email`, { method: 'POST', body: { to } });

// ---- canned replies ----

/** An answer the team wrote once; `category` is a ticket category, or '' for any. */
export type Canned = { id: string; title: string; category: string; body: string; active: boolean; updatedAt: string };
const cannedAt = (org: string, reply: string) => `${supportApi(org)}/canned-replies/${id(reply)}`;
/** The replies by name; `offered` leaves out the ones that are switched off. */
export const cannedPath = (org: string, asked: Record<string, string> = {}) => withQuery(`${supportApi(org)}/canned-replies`, new URLSearchParams(asked).toString());
export const saveCanned = (org: string, reply: string | null, body: { title: string; category: string; body: string; active: boolean }) =>
  request<Canned>(reply ? cannedAt(org, reply) : cannedPath(org), { method: reply ? 'PUT' : 'POST', body });
export const deleteCanned = (org: string, reply: string) => request<null>(cannedAt(org, reply), { method: 'DELETE' });

// ---- customers ----

export type HistoryItem = { module: 'tickets' | 'callbacks' | 'chats' | 'problems' | 'faq-submissions'; id: string; no: string | null; title: string; status: string; at: string };
export type CustomerHistory = {
  name: string | null;
  email: string | null;
  phone: string | null;
  firstSeen: string | null;
  lastSeen: string | null;
  openTickets: number;
  rating: number | null;
  counts: Record<HistoryItem['module'], number>;
  items: HistoryItem[];
  /** Their latest orders in the shop. */
  orders: ShopOrder[];
};
export type ShopOrder = { number: string; status: string; payment: string; total: number | null; items: string; at: string };
/** Someone who wrote or called before. */
export type KnownCustomer = { name: string | null; email: string | null; phone: string | null; lastSeen: string; records: number };
export const findCustomersPath = (org: string, q: string) => withQuery(`${supportApi(org)}/customers`, new URLSearchParams({ q }).toString());
export const customerPath = (org: string, email: string, phone: string) => `${supportApi(org)}/customer?${new URLSearchParams({ email, phone }).toString()}`;

// ---- callbacks ----

export const requestCallback = (org: string, body: { name: string; phone: string; email: string; reason: string; preferredTime: string | null }) =>
  request<{ callback: PortalRecord }>(`${supportApi(org)}/callbacks`, { method: 'POST', body });
export const callbackOutcome = (org: string, callback: string, body: { action: 'contacted' | 'close'; durationMinutes: number | null; conclusion: string }) =>
  request<{ callback: PortalRecord }>(`${supportApi(org)}/callbacks/${id(callback)}/outcome`, { method: 'POST', body });

export const checkReason = (org: string, reason: string) =>
  request<{ clear: boolean; message: string }>(`${supportApi(org)}/callbacks/check`, { method: 'POST', body: { reason } });

// ---- chats ----

/** `presence`: whether the visitor is there and typing; null for a chat an agent logged. */
export type Presence = { online: boolean; typing: boolean };
export type ChatDetail = { chat: PortalRecord; messages: PortalRecord[]; ticket?: PortalRecord; presence?: Presence | null; closesAt?: string | null };
export const chatPath = (org: string, chat: string) => `${supportApi(org)}/chats/${id(chat)}`;
export const sendChatMessage = (org: string, chat: string, body: string, attachments: FileValue[]) =>
  request<ChatDetail>(`${chatPath(org, chat)}/messages`, { method: 'POST', body: { body, role: 'agent', attachments } });
export const chatAction = (org: string, chat: string, action: 'claim' | 'close' | 'read' | 'ticket' | 'customer') =>
  request<ChatDetail>(`${chatPath(org, chat)}/${action}`, { method: 'POST', body: {} });
/** Shows the visitor that an agent is typing. */
export const sayTyping = (org: string, chat: string) => request<null>(`${chatPath(org, chat)}/typing`, { method: 'POST', body: {} });
export const nameVisitor = (org: string, chat: string, body: { visitor: string; email: string; phone: string }) =>
  request<ChatDetail>(`${chatPath(org, chat)}/visitor`, { method: 'PUT', body });
export const reopenChat = (org: string, chat: string, reason: string) =>
  request<ChatDetail>(`${chatPath(org, chat)}/reopen`, { method: 'POST', body: { reason } });

// ---- FAQ submissions ----

export const convertQuestion = (org: string, submission: string, body: { question: string; answer: string; category: string; active: boolean }) =>
  request<{ submission: PortalRecord; faq: PortalRecord }>(`${supportApi(org)}/faq-submissions/${id(submission)}/convert`, { method: 'POST', body });
export const ignoreQuestion = (org: string, submission: string) =>
  request<{ submission: PortalRecord }>(`${supportApi(org)}/faq-submissions/${id(submission)}/ignore`, { method: 'POST', body: {} });

// ---- reported problems ----

export const reportProblem = (org: string, body: Record<string, unknown>) =>
  request<{ problem: PortalRecord }>(`${supportApi(org)}/problems`, { method: 'POST', body });
/** Moves a report on with the plain record API (there is nothing more to it). */
export const saveRecord = (org: string, module: string, record: PortalRecord, values: Record<string, unknown>) =>
  request<PortalRecord>(recordApi(org, module, record.id), { method: 'PUT', body: { values: { ...record.values, ...values }, version: record.version } });

// ---- learnings ----

export type LearningInput = {
  title: string;
  description: string;
  topic: string;
  language: string;
  videoUrl: string;
  /** A video sent from a device (`sendVideo`): it takes the place of the link. */
  videoFile?: string;
  thumbnail: unknown;
  durationSec: number;
  status: string;
  sortOrder: number;
  /** The same recording in other languages: a link to a video or sound file, or a sent video (`file`). */
  audioVersions?: AudioVersion[];
  /** Who may watch it, where it belongs and its jump points; what is left out stays as it is. */
  audience?: Audience;
  audienceEmails?: string[];
  audienceRoles?: string[];
  area?: string;
  playlist?: string;
  chapters?: Chapter[];
};
export type Audience = 'everyone' | 'staff' | 'customers' | 'chosen';
/** A jump point inside a video, in whole seconds from its start. */
export type Chapter = { startSec: number; title: string };
/** The chapters a learning keeps (a JSON list in its values), in time order. */
export function chaptersOf(value: unknown): Chapter[] {
  try {
    const list: unknown = JSON.parse(typeof value === 'string' ? value : '[]');
    return Array.isArray(list) ? (list as Chapter[]).toSorted((a, b) => a.startSec - b.startSec) : [];
  } catch {
    return [];
  }
}
export type AudioVersion = { language: string; url: string; file?: string; durationSec?: number | null };
/** One other language as the learning keeps it; `kind` says whether it is a video or only a sound track. */
export type KeptVersion = { language: string; url: string; file: string | null; durationSec: number; kind: 'video' | 'audio' };
/** The other languages a learning keeps (a JSON list in its values). */
export function versionsOf(value: unknown): KeptVersion[] {
  try {
    const list: unknown = JSON.parse(typeof value === 'string' ? value : '[]');
    return Array.isArray(list) ? (list as KeptVersion[]) : [];
  } catch {
    return [];
  }
}
export const createLearning = (org: string, body: LearningInput) => request<{ learning: PortalRecord }>(`${supportApi(org)}/learnings`, { method: 'POST', body });
export const updateLearning = (org: string, learning: string, body: LearningInput & { version: number }) =>
  request<{ learning: PortalRecord }>(`${supportApi(org)}/learnings/${id(learning)}`, { method: 'PUT', body });

const learningPath = (org: string, learning: string) => `${supportApi(org)}/learnings/${id(learning)}`;
export const publishLearning = (org: string, learning: string, status: 'draft' | 'published') =>
  request<{ learning: PortalRecord }>(`${learningPath(org, learning)}/status`, { method: 'POST', body: { status } });
export const deleteLearning = (org: string, learning: string) => request<null>(learningPath(org, learning), { method: 'DELETE' });

/** What the server read from a video that was sent. */
export type SentVideo = { video: { id: string; name: string; mime: string; size: number }; durationSec: number | null; width: number | null; height: number | null; vertical: boolean | null };

/** Sends a video in pieces (the most a request holds), then has the server look at it. `progress` is the part sent, 0 to 1. */
export async function sendVideo(org: string, file: File, progress: (done: number) => void): Promise<SentVideo> {
  const at = `${supportApi(org)}/learnings/video`;
  const { upload, partBytes } = await request<{ upload: string; partBytes: number }>(at, { method: 'POST', body: { name: file.name, size: file.size } });
  for (let from = 0, n = 0; from < file.size; from += partBytes, n += 1) {
    const sent = await fetch(`${at}/${id(upload)}/${n}`, {
      method: 'POST', headers: { 'content-type': 'application/octet-stream', 'x-portal-request': '1' }, credentials: 'same-origin', body: file.slice(from, from + partBytes),
    });
    if (!sent.ok) throw new Error('The video could not be sent. Try again.');
    progress(Math.min(1, (from + partBytes) / file.size));
  }
  return request<SentVideo>(`${at}/${id(upload)}/done`, { method: 'POST' });
}
/** Where a learning's sent video plays for members. */
export const videoSrc = (org: string, learning: string) => `${learningPath(org, learning)}/video`;
/** Where the video sent for one of its other languages plays for members. */
export const versionSrc = (org: string, learning: string, language: string) => `${videoSrc(org, learning)}/${id(language)}`;

/** One line of a track, in milliseconds. */
export type SubtitleCue = { start: number; end: number; text: string };
export type SubtitleTrack = {
  id: string;
  version: number;
  language: string;
  madeBy: 'person' | 'translation' | 'speech';
  checked: boolean;
  videoChanged: boolean;
  cues: SubtitleCue[];
  updatedAt: string;
};
/** `canListen`: a speech service is connected, so a track can be written from the video. */
export type SubtitleTracks = { items: SubtitleTrack[]; canListen: boolean };
export const subtitlesPath = (org: string, learning: string) => `${learningPath(org, learning)}/subtitles`;
const trackPath = (org: string, learning: string, language: string) => `${subtitlesPath(org, learning)}/${id(language)}`;
/** The version makes a player load a changed file again. */
export const subtitlesFile = (org: string, learning: string, t: SubtitleTrack) => `${trackPath(org, learning, t.language)}/file?v=${t.version}`;
export const saveSubtitles = (org: string, learning: string, language: string, body: { file?: string; cues?: SubtitleCue[]; version?: number }) =>
  request<{ items: SubtitleTrack[] }>(trackPath(org, learning, language), { method: 'PUT', body });
export const deleteSubtitles = (org: string, learning: string, language: string) => request<{ items: SubtitleTrack[] }>(trackPath(org, learning, language), { method: 'DELETE' });
export const translateSubtitles = (org: string, learning: string, language: string, to: string) =>
  request<{ items: SubtitleTrack[] }>(`${trackPath(org, learning, language)}/translate`, { method: 'POST', body: { to } });
export const listenForSubtitles = (org: string, learning: string) => request<{ items: SubtitleTrack[] }>(`${subtitlesPath(org, learning)}/listen`, { method: 'POST', body: {} });

// ---- the Learning console ----

/** How far a person got in a video; `resumeSec` is where watching starts again. */
export type Progress = { positionSec: number; resumeSec: number; percent: number; done: boolean; updatedAt: string };
export type LearnItem = {
  id: string;
  title: string;
  description: string | null;
  topic: string;
  topicLabel: string | null;
  area: string;
  areaLabel: string | null;
  language: string;
  languageLabel: string;
  durationSec: number;
  audience: Audience;
  playlist: string | null;
  playlistTitle: string | null;
  /** Its place in its playlist, from 1. */
  position: number | null;
  /** A file id: `fileUrl` gives its address. */
  thumbnail: string | null;
  vertical: boolean | null;
  chapters: number;
  progress: Progress | null;
};
type Facet = { value: string; label: string; count: number };
export type LearnLibrary = {
  items: LearnItem[];
  total: number;
  page: number;
  pageSize: number;
  continue: LearnItem[];
  next: LearnItem[];
  facets: { topics: Facet[]; areas: Facet[]; languages: Facet[]; playlists: Array<Facet & { done: number }> };
  stats: { total: number; done: number; started: number };
};
export type LearnQuery = { q: string; topic: string; area: string; playlist: string; language: string; show: string; page: number };
const learnPath = (org: string, rest = '') => `${supportApi(org)}/learn${rest}`;
export const libraryPath = (org: string, q: LearnQuery) =>
  withQuery(learnPath(org), new URLSearchParams(Object.entries(q).filter(([, v]) => v !== '' && v !== 0 && v !== 1).map(([k, v]) => [k, String(v)])).toString());
export type WatchAnswer = {
  item: LearnItem;
  videoUrl: string | null;
  audioVersions: Array<{ language: string; label: string; url: string; kind: string }>;
  subtitles: Array<{ language: string; url: string }>;
  chapters: Chapter[];
  progress: Progress | null;
  playlist: { id: string; title: string; items: Array<{ id: string; title: string; durationSec: number; done: boolean; current: boolean }>; previous: string | null; next: string | null } | null;
  next: LearnItem[];
};
export const watchPath = (org: string, learning: string) => learnPath(org, `/${id(learning)}`);
/** Writes down where the person is in a video; `done` marks it finished or not, left out the position says. */
export const saveProgress = (org: string, learning: string, body: { positionSec?: number; done?: boolean }) =>
  request<{ progress: Progress }>(`${watchPath(org, learning)}/progress`, { method: 'PUT', body });
export const restartLearning = (org: string, learning: string) => request<null>(`${watchPath(org, learning)}/progress`, { method: 'DELETE' });

// ---- playlists ----

export type PlaylistVideo = { id: string; title: string; status: string; durationSec: number };
export type Playlist = { id: string; version: number; title: string; description: string | null; area: string; areaLabel: string | null; active: boolean; sortOrder: number; videos: PlaylistVideo[] };
export type Playlists = { items: Playlist[]; unplaced: PlaylistVideo[] };
export const playlistsPath = (org: string) => `${supportApi(org)}/playlists`;
export type PlaylistInput = { title: string; description: string; area: string; sortOrder: number; active: boolean; version?: number };
export const savePlaylist = (org: string, body: PlaylistInput, playlist?: string) =>
  request<{ playlist: PortalRecord }>(playlist ? `${playlistsPath(org)}/${id(playlist)}` : playlistsPath(org), { method: playlist ? 'PUT' : 'POST', body });
export const deletePlaylist = (org: string, playlist: string) => request<null>(`${playlistsPath(org)}/${id(playlist)}`, { method: 'DELETE' });
/** Puts these learnings in the playlist in this order; those it had and are not named leave it. */
export const orderPlaylist = (org: string, playlist: string, ids: string[]) =>
  request<Playlists>(`${playlistsPath(org)}/${id(playlist)}/order`, { method: 'POST', body: { ids } });

export type Metrics = { views: number; plays: number; likes: number; comments: number; saves: number; shares: number; downloads: number; helpful: number; notHelpful: number; linkClicks: number };
export type Insights = Metrics & {
  from: string;
  to: string;
  published: number;
  total: number;
  uniqueViewers: number;
  completedViews: number;
  completionRate: number;
  helpfulRate: number;
  daily: Array<Metrics & { date: string }>;
  top: Array<Metrics & { id: string; title: string; status: string }>;
  byTopic: Array<{ key: string; label: string; views: number; plays: number }>;
  byLanguage: Array<{ key: string; label: string; views: number; plays: number }>;
};
export const insightsPath = (org: string, from: string, to: string, learning = '') =>
  `${supportApi(org)}/insights?${new URLSearchParams({ from, to, ...(learning ? { learning } : {}) }).toString()}`;

// ---- team training ----

/** How far one colleague is with the videos meant for them, and what they watched in the days asked for. */
export type TeamLine = { email: string; name: string; role: string; videos: number; done: number; started: number; percent: number; minutes: number; activeDays: number; streak: number; lastAt: string | null };
export type TeamReport = { from: string; to: string; videos: number; areas: Array<{ value: string; label: string }>; people: TeamLine[] };
/** `played`: the share of the video that really played; null when nobody can tell. `skipped`: finished without watching most of it. */
export type TeamVideo = { id: string; title: string; durationSec: number; done: boolean; percent: number; played: number | null; skipped: boolean; lastAt: string | null };
export type TeamPerson = { from: string; to: string; person: TeamLine; videos: TeamVideo[]; daily: Array<{ date: string; minutes: number }> };
export const teamPath = (org: string, asked: { from: string; to: string; area: string }, email = '') =>
  `${supportApi(org)}/team-training${email && `/${id(email)}`}?${new URLSearchParams(asked).toString()}`;

// ---- dashboard ----

/** A number, and the list it counts: the page and its filters as an address has them; no page when none lists it. */
export type BoardTile = { id: string; label: string; hint: string; value: number; section: string | null; filters: Record<string, string> };
export type Quality = { onTime: number; due: number; replied: number; firstReplyMinutes: number | null; solvingMinutes: number | null; rated: number; satisfied: number; ratingAverage: number | null };
/** What the period is put next to: the days just before it, or the same dates a year earlier. */
export type Compare = 'before' | 'year';
export type Count = { key: string; count: number };
export type Board = {
  from: string;
  to: string;
  days: number;
  now: BoardTile[];
  period: Array<BoardTile & { before: number }>;
  compare: Compare;
  beforeFrom: string;
  beforeTo: string;
  daily: Array<{ date: string; opened: number; resolved: number; chats: number; callbacks: number; alerts: number; firstReplyMinutes: number | null; solvingMinutes: number | null }>;
  quality: Quality & { parts: Record<'status' | 'priority' | 'category' | 'channel' | 'rating' | 'problem', Count[]> };
  before: Quality;
  agents: Array<{ agent: string; resolved: number; rated: number; rating: number | null; solvingMinutes: number | null }>;
};
export const dashboardPath = (org: string, from: string, to: string, compare: Compare = 'before') => `${supportApi(org)}/dashboard?${new URLSearchParams({ from, to, compare }).toString()}`;

// ---- mail automation ----

export type MailRule = { replyTemplate: string; aiEnabled: boolean; ticketType: string; active: boolean; slaMinHours: number; slaMaxHours: number; fromInbox: boolean };
export const saveMailRule = (org: string, mailbox: string, body: MailRule & { version: number }) =>
  request<{ mailbox: PortalRecord }>(`${supportApi(org)}/mailboxes/${id(mailbox)}/rule`, { method: 'PUT', body });
export const previewMail = (org: string, body: { mailbox: string; replyTemplate: string; slaMinHours: number; slaMaxHours: number; aiEnabled: boolean }) =>
  request<{ text: string; byAi: boolean; note?: string }>(`${supportApi(org)}/mail/preview`, { method: 'POST', body });

export type MailThread = {
  id: string;
  fromName: string | null;
  fromEmail: string | null;
  subject: string | null;
  mailbox: string | null;
  reference: string | null;
  byAi: boolean;
  reply: string | null;
  at: string;
  ticket: string | null;
  problem: string | null;
  status: string | null;
};
export const threadsPath = (org: string) => `${supportApi(org)}/mail/threads`;

/** "When an email says one of these words, file its ticket like this." Empty values leave the ticket as it is. */
export type WordRule = { words: string[]; category: string; priority: string; assignee: string };
export const mailboxPath = (org: string, mailbox: string) => `${supportApi(org)}/mailboxes/${id(mailbox)}`;
export const saveWords = (org: string, mailbox: string, rules: WordRule[]) =>
  request<{ mailbox: PortalRecord }>(`${mailboxPath(org, mailbox)}/words`, { method: 'PUT', body: { rules } });
/** The mailboxes with an incoming address. The address itself is shown once, when it is made. */
export type MailAddress = { mailbox: string; since: string; lastUsedAt: string | null };
/** An inbox connected in Integrations that mails were told of, whether a support mailbox takes them, and whether its email account works. */
export type ConnectedInbox = { mailbox: string; taken: boolean; lastAt: string; state: 'connected' | 'failed' | 'expiring'; why: string | null };
export type MailSources = { items: MailAddress[]; inboxes?: ConnectedInbox[] };
export const addressesPath = (org: string) => `${supportApi(org)}/mail/addresses`;
export const makeAddress = (org: string, mailbox: string) => request<{ url: string }>(`${mailboxPath(org, mailbox)}/address`, { method: 'POST', body: {} });
export const stopAddress = (org: string, mailbox: string) => request<null>(`${mailboxPath(org, mailbox)}/address`, { method: 'DELETE' });

// ---- alert rules ----

/** How the last message of each rule went, by the rule's id. */
export type AlertResult = { status: string | null; error: string | null; at: string };
export const alertResultsPath = (org: string) => `${supportApi(org)}/alert-rules/results`;
/** A channel of the Slack workspace, as Integrations lists it. */
export type SlackChannel = { id: string; name: string; private: boolean; member: boolean };
export const alertChannelsPath = (org: string) => `${supportApi(org)}/alert-rules/channels`;
export const testAlert = (org: string, rule: string) =>
  request<{ message: PortalRecord }>(`${supportApi(org)}/alert-rules/${id(rule)}/test`, { method: 'POST', body: {} });

// ---- playbook ----

export type PlaybookAnswer = { known: boolean; answer: string; sources: Array<{ id: string; question: string }> };
export const askPlaybook = (org: string, question: string) =>
  request<PlaybookAnswer>(`${supportApi(org)}/playbook/ask`, { method: 'POST', body: { question } });

// ---- values ----

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** Says that a Support page of this person is open, and hears whether new chats go to them. */
export const sayHere = (org: string) => request<{ takesChats: boolean }>(`/api/o/${encodeURIComponent(org)}/support/here`, { method: 'POST' });

/** A visitor's comment under a learning, as the team sees it. */
export type LearningComment = { id: string; author: string; text: string; at: string };
export const commentsPath = (org: string, learning: string) => `${learningPath(org, learning)}/comments`;
export const removeComment = (org: string, learning: string, comment: string, reason: string) =>
  request<{ items: LearningComment[] }>(`${commentsPath(org, learning)}/${encodeURIComponent(comment)}/remove`, { method: 'POST', body: { reason } });
