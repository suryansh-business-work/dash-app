/** Team chat and calls (`/api/o/:org/admin/chat/...`): the shapes the server answers with, and its paths. */
import { request, t } from '@dashapp/platform-ui';
import { adminApi } from '../api.ts';

export type Presence = 'available' | 'busy' | 'away' | 'offline';
export type Person = { email: string; name: string; role: string; online: boolean; status: Presence };
export type Thread = {
  id: string; kind: 'channel' | 'direct'; name: string; topic: string; private: boolean; members: string[]; with: string;
  joined: boolean; createdBy: string; archived: boolean; lastAt: string; lastText: string; unread: number;
};
export type Reaction = { by: string; emoji: string };
/** A file of a message; its bytes are at `fileApi`. */
export type ChatFile = { id: string; name: string; mime: string; size: number; voice: { seconds: number; peaks: number[] } | null };
export type Place = { lat: number; lng: number; label: string };
export type Message = {
  id: string; thread: string; from: string; text: string; replyTo: string | null; mentions: string[]; reactions: Reaction[];
  at: string; editedAt: string | null; deletedAt: string | null; pinnedAt: string | null; pinnedBy: string | null; edits: number; files: ChatFile[];
  /** Who wrote a forwarded message first. */
  forwardedFrom: string | null;
  place: Place | null;
};
export type ChatSettings = { enterSends: boolean; textSize: 'small' | 'normal' | 'large'; sounds: boolean };
/** What the page behind a link says of itself. */
export type LinkCard = { title: string; description: string; site: string; host: string };
/** `status` and `settings` are what one chose for oneself. */
export type Overview = { me: string; manages: boolean; status: Presence; settings: ChatSettings; people: Person[]; threads: Thread[] };
/** Until when a conversation reached someone, and until when they read it. */
export type Mark = { email: string; readAt: string | null; gotAt: string | null };
export type ThreadPage = { thread: Thread; messages: Message[]; pinned: Message[]; more: boolean; marks: Mark[] };
/** How the recording of a call stands while it goes on. */
export type LiveRecording = { id: string; by: string; status: 'asking' | 'on' | 'refused' | 'done'; agreed: string[]; refusedBy: string | null };
/** A recording of a call that is over; `words` is how far writing down what was said is. */
export type CallRecording = {
  id: string; call: string; by: string; at: string; agreed: string[]; seconds: number; peaks: number[]; words: '' | 'writing' | 'done' | 'failed'; why: string;
  deletedBy: string | null; deletedAt: string | null;
};
export type Call = {
  id: string; thread: string; by: string; video: boolean; people: string[]; joined: string[]; declined: string[];
  status: 'ringing' | 'live' | 'ended' | 'missed' | 'declined'; startedAt: string; answeredAt: string | null; endedAt: string | null; durationMs: number;
  /** Who shows their screen. */
  sharing: string | null;
  recording: LiveRecording | null;
};
export type CallList = { items: Array<Call & { recordings: CallRecording[] }>; ice: RTCIceServer[] };

/** What the live stream says of a thread (`admin.chat`). */
export type ChatEvent = { type: 'thread' | 'message' | 'changed' | 'typing' | 'mark' | 'status'; thread: string; by?: string; message?: Message; mark?: Mark };
/** What the live stream says of a call (`admin.call`). */
export type CallEvent =
  | { type: 'ring' | 'joined' | 'declined' | 'left' | 'screen' | 'recording'; call: Call; email?: string }
  | { type: 'recorded'; callId: string }
  | { type: 'signal'; callId: string; from: string; kind: 'offer' | 'answer' | 'candidate'; data: unknown };

/** The reactions at hand; the others are in the picker. */
export const REACTIONS = ['👍', '❤️', '😂', '🎉', '😮', '😢', '🙏', '✅'] as const;

export const chatApi = (org: string, path = '') => `${adminApi(org)}/chat${path}`;
const id = (s: string) => encodeURIComponent(s);
export const threadApi = (org: string, thread: string, rest = '') => chatApi(org, `/threads/${id(thread)}${rest}`);
export const messageApi = (org: string, message: string, rest = '') => chatApi(org, `/messages/${id(message)}${rest}`);
export const callApi = (org: string, call: string, rest: string) => chatApi(org, `/calls/${id(call)}${rest}`);

export const recordingApi = (org: string, recording: string, rest = '') => chatApi(org, `/recordings/${id(recording)}${rest}`);
export const linkCardApi = (org: string, url: string) => chatApi(org, `/link-card?url=${encodeURIComponent(url)}`);
export const fileApi = (org: string, file: string) => chatApi(org, `/files/${id(file)}`);

export const post = <T>(path: string, body: unknown = {}) => request<T>(path, { method: 'POST', body });

/** The name of someone, or the part of their email before the @. */
export function nameOf(people: Person[], email: string): string {
  return people.find((p) => p.email === email)?.name || email.split('@')[0]!;
}

/** How someone shows now; who left the organization is not here. */
export const statusOf = (people: Person[], email: string): Presence => people.find((p) => p.email === email)?.status ?? 'offline';

/** What a thread is called on screen. */
export function titleOf(t: Thread, people: Person[]): string {
  return t.kind === 'channel' ? `# ${t.name}` : nameOf(people, t.with);
}

/** A message in one line: its words, its place or the names of its files. */
export const inShort = (m: Message): string => m.text || (m.place && t('Place: {{label}}', { label: m.place.label || t('on the map') })) || m.files.map((f) => (f.voice ? t('Voice note') : f.name)).join(', ');
