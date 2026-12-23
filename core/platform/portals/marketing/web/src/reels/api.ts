/** The reel studio on the server: reels, their timelines, versions, media, AI help, checks, results and exports. */
import { orgApi, request, type PortalRecord } from '@dashapp/platform-ui';

export type Source = { kind: 'upload' | 'stock' | 'url' | 'voice' | 'ai'; url: string; name: string; mime: string; thumb: string; ms: number };
export type Clip = {
  id: string; kind: 'video' | 'image' | 'audio' | 'text'; label: string; source: Source | null; start: number; duration: number; trim: number;
  volume: number; text: string; x: number; y: number; size: number; color: string;
};
export type Track = { id: string; kind: 'video' | 'audio' | 'text'; name: string; clips: Clip[] };
export type Cue = { start: number; end: number; text: string };
export type Voice = { script: string; language: string; wpm: number; voice?: string };
export type Timeline = { version: number; aspect: string; tracks: Track[]; subtitles: Cue[]; voice: Voice };

export type Reel = PortalRecord & { variants?: number };
export type VersionRow = { id: string; number: number; origin: string; note: string; durationMs: number; at: string; by: string };
export type Job = {
  id: string; reel: string; format: string; resolution: string; status: string; progress: number; fileUrl: string; error: string;
  versionNumber: number; durationMs: number; createdAt: string; finishedAt: string; subtitles?: boolean;
};
export type Variant = { id: string; name: string; aspect: string; platform: string | null; status: string; variantLabel: string | null };
export type Detail = {
  reel: Reel; timeline: Timeline; versions: VersionRow[]; variants: Variant[]; parent: { id: string; name: string } | null; exports: Job[];
};
export type Saved = { reel: Reel; timeline: Timeline };
export type Library = { items: Array<{ id: string; width: number; height: number; size: number; source: Source }>; total: number; page: number; pageSize: number; told: boolean };
export type Stock = { items: Array<{ title: string; author: string; license: string; link: string; source: Source }> };
export type Issue = { level: 'error' | 'warning'; code: string; message: string; clip: string | null };
export type Report = { ok: boolean; errors: number; warnings: number; duration_ms: number; platform: string; issues: Issue[] };
export type Op = {
  op: string; id?: string; track?: string; text?: string | null; label?: string | null; start?: number | null; duration?: number | null; trim?: number | null;
  volume?: number | null; x?: number | null; y?: number | null; size?: number | null; color?: string | null; value?: string | null;
};
export type Change = { kind: 'add' | 'change' | 'remove'; what: string };
export type Proposal = { summary: string; ops: Op[]; changes: Change[]; rev: number; timeline?: Timeline; durationMs?: number };
export type Metrics = { views: number; likes: number; comments: number; shares: number; rate: number | null };
export type Results =
  | { linked: false; reel: string }
  | { linked: true; reel: string; post: { id: string; title: string | null; network: string | null; status: string | null; url: string | null; publishedAt: string | null }; metrics: Metrics; average: Metrics | null; others: number };
export type AllResults = { reels: Array<{ id: string; name: string; platform: string | null; metrics: Metrics; post: string }>; total: Metrics; count: number };

const base = (org: string) => `${orgApi(org)}/reels`;
const enc = encodeURIComponent;
const send = <T>(path: string, body: unknown, method: 'POST' | 'PUT' = 'POST') => request<T>(path, { method, body });

export const listPath = (org: string, q: string, status: string) => `${base(org)}?${new URLSearchParams({ q, status }).toString()}`;
export const detailPath = (org: string, id: string) => `${base(org)}/${enc(id)}`;
export const checksPath = (org: string, id: string) => `${detailPath(org, id)}/checks`;
export const resultsPath = (org: string, id: string) => `${detailPath(org, id)}/results`;
export const allResultsPath = (org: string) => `${base(org)}/results`;
export const libraryPath = (org: string, kind: string, q: string, page: number) => `${base(org)}/library?${new URLSearchParams({ kind, q, page: String(page) }).toString()}`;

export type NewReel = { name: string; aspect: string; platform: string; caption: string };
export type Meta = { name?: string; platform?: string; caption?: string; status?: string; post?: string };
export const createReel = (org: string, body: NewReel) => send<Saved>(base(org), body);
export const saveMeta = (org: string, id: string, body: Meta) => send<Saved>(detailPath(org, id), body, 'PUT');
export const saveTimeline = (org: string, id: string, timeline: Timeline, rev: number, note: string) => send<Saved>(`${detailPath(org, id)}/timeline`, { timeline, rev, note }, 'PUT');
export const makeVariant = (org: string, id: string, body: { label: string; aspect?: string; platform?: string }) => send<Saved>(`${detailPath(org, id)}/variants`, body);
export const restoreVersion = (org: string, id: string, version: string) => send<Saved>(`${detailPath(org, id)}/versions/${enc(version)}/restore`, {});
export const writeVoice = (org: string, id: string, script: string, wpm: number) => send<Saved>(`${detailPath(org, id)}/voice`, { script, wpm });
export type Speak = { voice: string; speed: number; rev: number };
export type Spoken = Saved & { voice: { audio: boolean; ms: number; voice: string; provider: string | null } };
export const speakVoice = (org: string, id: string, body: Speak) => send<Spoken>(`${detailPath(org, id)}/voice/speak`, body);
export type Picture = { source: Source; revisedPrompt: string | null };
export const makePicture = (org: string, id: string, prompt: string, shape: string) => send<Picture>(`${detailPath(org, id)}/picture`, { prompt, shape });
export type Wish = { prompt: string; aspect: string; seconds: number; platform: string; reel?: string };
export const aiCreate = (org: string, body: Wish) => send<Saved>(`${base(org)}/ai-create`, body);
export const askChat = (org: string, id: string, message: string) => send<Proposal>(`${detailPath(org, id)}/chat`, { message });
export const acceptChat = (org: string, id: string, ops: Op[], rev: number) => send<Saved & { changes: Change[] }>(`${detailPath(org, id)}/chat/accept`, { ops, rev });
export const searchStock = (org: string, query: string, kind: string) => send<Stock>(`${base(org)}/stock`, { query, kind });
export const sourceFromUrl = (org: string, url: string, name: string) => send<{ source: Source }>(`${base(org)}/source-url`, { url, name });
export const startExport = (org: string, id: string, format: string, resolution: string, subtitles: boolean) =>
  send<Job>(`${detailPath(org, id)}/exports`, { format, resolution, subtitles });
export const exportsPath = (org: string, id: string) => `${detailPath(org, id)}/exports`;
