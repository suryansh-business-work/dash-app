import { useCallback, useEffect, useState } from 'react';
import type { AgentKind } from '../server/agents.ts';
import type { DbStatus } from '../server/db.ts';
import type { JobDetail } from '../server/jobs.ts';

export type { AgentKind } from '../server/agents.ts';
export type { PublicUser } from '../server/auth.ts';
export type { DbStatus } from '../server/db.ts';
export type { FileContent, FileEntry, StandardStat } from '../server/files.ts';
export type { JobDetail, JobStatus, JobSummary } from '../server/jobs.ts';
export type { LogLine } from '../server/logParser.ts';
export type { Settings } from '../server/settings.ts';

export const UNAUTHORIZED_EVENT = 'portal:unauthorized';

/** Thrown for failed requests; `fields` maps "field: message" errors from the server to form fields. */
export class ApiError extends Error {
  readonly status: number;
  readonly fields: Record<string, string>;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
    this.fields = Object.fromEntries(
      message.split('; ').flatMap((part) => {
        const separator = part.indexOf(': ');
        const field = part.slice(0, separator);
        return separator > 0 && /^\w+(\.\w+)*$/.test(field) ? [[field, part.slice(separator + 2)]] : [];
      }),
    );
  }
}

export type AgentStatus = { binary: string | null; skillLinked: boolean };
export type Overview = {
  repoRoot: string;
  skillDir: string;
  appsDir: string;
  standardsCount: number;
  filesCount: number;
  jobs: { total: number; running: number };
  agents: Record<AgentKind, AgentStatus>;
  db: DbStatus;
  recentJobs: JobDetail[];
};

export async function api<T>(path: string, options: { method?: string; body?: unknown } = {}): Promise<T> {
  const headers: Record<string, string> = { 'x-portal-request': '1' };
  if (options.body !== undefined) headers['content-type'] = 'application/json';
  const response = await fetch(`/api${path}`, {
    method: options.method ?? 'GET',
    headers,
    body: options.body === undefined ? undefined : JSON.stringify(options.body),
  });
  const data: unknown = await response.json().catch(() => null);
  if (!response.ok) {
    const message = typeof data === 'object' && data !== null && 'error' in data ? String(data.error) : `Request failed (${response.status})`;
    if (response.status === 401 && !path.startsWith('/auth/')) window.dispatchEvent(new Event(UNAUTHORIZED_EVENT));
    throw new ApiError(response.status, message);
  }
  return data as T;
}

/** Loads data on mount and exposes a reload function. */
export function useApi<T>(path: string | null) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(path !== null);

  const reload = useCallback(async () => {
    if (path === null) return;
    setLoading(true);
    try {
      setData(await api<T>(path));
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Request failed');
    } finally {
      setLoading(false);
    }
  }, [path]);

  useEffect(() => {
    void reload();
  }, [reload]);

  return { data, error, loading, reload, setData };
}

/** Builds a link that opens a file or folder in VS Code. */
export function vscodeUrl(absolutePath: string): string {
  return `vscode://file/${encodeURI(absolutePath.replaceAll('\\', '/'))}`;
}

export function joinPath(base: string, child: string): string {
  const separator = base.includes('\\') ? '\\' : '/';
  let end = base.length;
  while (end > 0 && (base[end - 1] === '\\' || base[end - 1] === '/')) end--;
  return `${base.slice(0, end)}${separator}${child}`;
}

export { toSlug } from '../server/slug.ts';
