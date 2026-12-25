/** The transcription studio's API (`/api/o/<org>/speech/jobs`): recordings written down by the speech service. */
import { ApiError, orgApi, request } from '@dashapp/platform-ui';

export type JobStatus = 'queued' | 'transcribing' | 'completed' | 'failed' | 'cancelled';
/** One line, in milliseconds; `speaker` may be empty. */
export type SpeechLine = { start: number; end: number; text: string; speaker?: string };
export type JobRow = {
  id: string; name: string; mime: string; size: number; language: string; heard: string; status: JobStatus; error: string;
  durationMs: number; provider: string; model: string; attempts: number; edited: boolean; session: string; part: number;
  by: string; createdAt: number; finishedAt: number; lines: number; text?: string;
};
export type Job = Omit<JobRow, 'lines'> & { lines: SpeechLine[]; text: string };
export type JobList = { jobs: JobRow[]; counts: Partial<Record<JobStatus, number>> };

export const FORMATS = [['txt', 'Text'], ['timestamped', 'Text with times'], ['srt', 'SubRip (.srt)'], ['vtt', 'WebVTT (.vtt)'], ['json', 'JSON']] as const;
export const LANGUAGES = [
  ['auto', 'Find it out'], ['en', 'English'], ['hi', 'Hindi'], ['es', 'Spanish'], ['fr', 'French'], ['de', 'German'], ['pt', 'Portuguese'],
  ['ar', 'Arabic'], ['bn', 'Bengali'], ['ta', 'Tamil'], ['te', 'Telugu'], ['mr', 'Marathi'], ['ja', 'Japanese'], ['zh', 'Chinese'],
] as const;
/** The largest recording the server keeps. */
export const MAX_MB = 25;

export const jobsPath = (org: string) => `${orgApi(org)}/speech/jobs`;
export const jobPath = (org: string, id: string) => `${jobsPath(org)}/${encodeURIComponent(id)}`;

/** Sends a recording as it is; the answer is the job, already being written down. */
export async function sendRecording(org: string, file: Blob, query: Record<string, string>): Promise<Job> {
  const res = await fetch(`${jobsPath(org)}?${new URLSearchParams(query).toString()}`, {
    method: 'POST',
    credentials: 'same-origin',
    headers: { 'content-type': file.type || 'application/octet-stream', 'x-portal-request': '1', accept: 'application/json' },
    body: file,
  });
  const body = await res.json().catch(() => ({})) as { error?: string; fields?: Record<string, string> };
  if (!res.ok) throw new ApiError(res.status, body.error ?? 'The recording could not be sent.', body.fields ?? {}, body);
  return body as unknown as Job;
}

export const retryJob = (org: string, id: string) => request<Job>(`${jobPath(org, id)}/retry`, { method: 'POST' });
export const cancelJob = (org: string, id: string) => request<Job>(`${jobPath(org, id)}/cancel`, { method: 'POST' });
export const deleteJob = (org: string, id: string) => request<unknown>(jobPath(org, id), { method: 'DELETE' });
export const saveLines = (org: string, id: string, lines: SpeechLine[]) => request<Job>(`${jobPath(org, id)}/lines`, { method: 'PUT', body: { lines } });

// ---- How a conversation went ----

export type ReviewScore = { criterion: string; ai: number; why: string; quote: string; corrected: { score: number; why: string; by: string; at: number } | null };
export type Reviewed = {
  overall: number | null; outdated: boolean; summary: string; commitments: string[]; objections: string[]; nextSteps: string[]; scores: ReviewScore[]; by: string; at: number;
};
export type ReviewPage = {
  figures: {
    speakers: Array<{ speaker: string; talkMs: number; share: number; words: number; wordsPerMinute: number; fillers: number; interruptions: number; longestMs: number }>;
    pauses: number; silentMs: number;
  };
  criteria: Array<{ key: string; label: string; weight: number }>;
  review: Reviewed | null;
  canManage: boolean;
};
export const reviewPath = (org: string, id: string) => `${jobPath(org, id)}/review`;
export const writeReview = (org: string, id: string) => request<unknown>(reviewPath(org, id), { method: 'POST' });
/** Another score in place of the AI's; null goes back to it. */
export const correctScore = (org: string, id: string, body: { criterion: string; score: number | null; why: string }) => request<unknown>(reviewPath(org, id), { method: 'PUT', body });

/** 75500 ms → "1:15.5"; an hour or more → "1:02:03.0". */
export function clockText(ms: number): string {
  const s = Math.max(0, ms) / 1000;
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  const rest = (s % 60).toFixed(1).padStart(4, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${rest}` : `${m}:${rest}`;
}
