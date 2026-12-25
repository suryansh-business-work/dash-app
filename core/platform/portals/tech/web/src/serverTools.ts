/** The server tools behind Tech (workers/server-tools): their paths, their answers and what each request sends. */
import { ApiError, request } from '@dashapp/platform-ui';
import type { Line } from './api.ts';

export type Held = { name: string; collections: number; documents: number };
export type BackupKind = 'scheduled' | 'manual' | 'before-restore' | 'uploaded';
export type Backup = {
  id: string; source: string; kind: BackupKind; status: 'completed' | 'failed'; name: string;
  startedAt: number; finishedAt: number; bytes: number; sha256: string; databases: Held[]; by: string; reason: string; error: string; file: boolean;
};
export type Job = {
  id: string; kind: 'backup' | 'restore' | 'clone' | 'app-build'; what: string; status: 'running' | 'completed' | 'failed'; stage: string;
  by: string; reason: string; startedAt: number; finishedAt: number; done: number; total: number; documents: number; error: string; stopped: string[];
};
export type InstallerRule = { auto: boolean; keep: number };
export type Overview =
  | { configured: false; reachable: false; locked: boolean }
  | { configured: true; reachable: false; why: string; locked: boolean }
  | {
    configured: true; reachable: true; locked: boolean; databases: string[];
    store: { files: number; bytes: number; free: number | null; total: number | null };
    staging: { ready: boolean; why?: string }; stagingName: string; stagingPhrase: string;
    schedule: { enabled: boolean; keepLast: number; nextRunAt: string | null }; installerRule: InstallerRule; history: Line[];
  };
export type Ready = Extract<Overview, { reachable: true }>;
export type Backups = { backups: Backup[]; job: Job | null };
export type Container = {
  id: string; service: string; image: string; state: string; running: boolean; health: string | null; startedAt: string; finishedAt: string | null;
  exitCode: number | null; outOfMemory: boolean; restarts: number; guarded: boolean; own: boolean;
  usage: { cpu: number | null; memory: number | null; memoryText: string } | null;
};
type Used = { cpu: number; cpuPeak: number; memory: number; memoryPeak: number };
/** What each service used in the last days, the busiest first, and the line of the chosen one. */
export type Usage = { days: number; chosen: string | null; services: Array<Used & { name: string }>; points: Array<Used & { at: string }> };
export type Command = { id: string; label: string; about: string; changes: boolean; line: string };
export type Output = { id: string; line: string; ok: boolean; output: string; ms: number };
export type AppVersion = {
  version: string; files: Array<{ name: string; bytes: number }>; bytes: number; at: number; by: string | null; sha256: string | null;
  removed: { at: number; by: string; files: number; bytes: number } | null;
};
/** `buildable`: made on this server; the others are sent here by their own workflow. */
export type KeptApp = { id: string; name: string; about: string; buildable: boolean; versions: AppVersion[] };
/** `builder`: this server can build apps. `job`: the build at work; `last`: the one that ended last. */
export type Installers = { configured: boolean; builder: boolean; stray: number; apps: KeptApp[]; job: Job | null; last: Job | null };
export type AuditLine = { at: number; by: string; action: string; target: string; reason: string; outcome: 'asked' | 'done' | 'refused' | 'failed'; detail: string };
export type Activity = { lines: AuditLine[]; jobs: Job[] };

const base = (org: string) => `/api/o/${encodeURIComponent(org)}/tech/server-tools`;
/** The address of one tool; the overview without a name. */
export const toolPath = (org: string, tool = '') => (tool ? `${base(org)}/${tool}` : base(org));
export const usagePath = (org: string, days: number, service: string) =>
  `/api/o/${encodeURIComponent(org)}/tech/container-usage?days=${days}${service ? `&service=${encodeURIComponent(service)}` : ''}`;
export const backupFile = (org: string, id: string) => `${base(org)}-file/${id}`;
export const appFile = (org: string, app: string, version: string, name: string) => [`${base(org)}-app`, app, version, encodeURIComponent(name)].join('/');
/** Asks for something to be done. Everything that changes something says why. */
export const ask = <T = unknown>(org: string, tool: string, body: { reason: string } & Record<string, unknown>) =>
  request<T>(toolPath(org, tool), { method: 'POST', body });

/** What has to be typed before databases are put back: the server asks for the same. */
export const restorePhrase = (databases: string[]) => (databases.length === 1 ? databases[0]! : `restore ${databases.length} databases`);

async function sendPiece(org: string, id: string, at: number, piece: Blob) {
  const response = await fetch(`${base(org)}-piece/${id}?at=${at}`, { method: 'POST', credentials: 'same-origin', headers: { 'x-portal-request': '1' }, body: piece });
  if (response.ok) return;
  const said = await response.json().catch(() => null) as { error?: string } | null;
  throw new ApiError(response.status, said?.error ?? 'A piece of the file did not arrive. Send it again.');
}

/** Sends a backup file in pieces and has the server look inside it; `onProgress` hears the share that arrived. */
export async function sendBackup(org: string, file: File, source: string, reason: string, onProgress: (share: number) => void): Promise<Backup> {
  const { id, piece } = await ask<{ id: string; piece: number }>(org, 'uploads', { source, size: file.size, reason });
  for (let at = 0; at < file.size; at += piece) {
    await sendPiece(org, id, at, file.slice(at, at + piece));
    onProgress(Math.min(1, (at + piece) / file.size));
  }
  return (await ask<{ backup: Backup }>(org, `uploads/${id}/finish`, { source, name: file.name, size: file.size, reason })).backup;
}
