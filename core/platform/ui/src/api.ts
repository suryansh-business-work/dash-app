import { useCallback, useEffect, useState } from 'react';
import { t } from './i18n/texts.ts';
import type { Closed, FileValue, Sort } from './types.ts';

/** A failed request. `fields` maps field keys to messages; `body` is the parsed error body (409 carries `current`). */
export class ApiError extends Error {
  readonly status: number;
  readonly fields: Record<string, string>;
  readonly body: unknown;

  constructor(status: number, message: string, fields: Record<string, string> = {}, body: unknown = null) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.fields = fields;
    this.body = body;
  }
}

/** The newer version of what was being saved, when somebody else saved it meanwhile (a 409 answer carries it). */
export function newerOf<T>(error: unknown): T | null {
  if (!(error instanceof ApiError) || error.status !== 409) return null;
  return (error.body as { current?: T } | null)?.current ?? null;
}

/** Adds `return=<current page>` to the sign-in URL unless it already names one. */
export function loginUrl(login: string, current: string): string {
  const url = new URL(login, current);
  if (!url.searchParams.has('return')) url.searchParams.set('return', current);
  return url.toString();
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** Turns an error response into an ApiError: `{ error, fields? }`, or a generic message for anything else. */
export function toApiError(status: number, body: unknown): ApiError {
  // The server answers in English; what it always says the same way is translated like the rest.
  const message = isObject(body) && typeof body.error === 'string' && body.error ? t(body.error) : t('Request failed ({{status}})', { status: String(status) });
  const fields: Record<string, string> = {};
  if (isObject(body) && isObject(body.fields)) {
    for (const [key, value] of Object.entries(body.fields)) if (typeof value === 'string') fields[key] = t(value);
  }
  return new ApiError(status, message, fields, body);
}

export type RequestOptions = { method?: 'GET' | 'POST' | 'PUT' | 'DELETE'; body?: unknown; signal?: AbortSignal };

/**
 * Same-origin JSON request. Writes carry `x-portal-request: 1`. A 401 sends the browser to the sign-in page
 * (with `return` set to this page) and still rejects, so callers stop.
 */
export async function request<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const method = options.method ?? 'GET';
  const headers: Record<string, string> = { accept: 'application/json' };
  if (method !== 'GET') headers['x-portal-request'] = '1';
  // The browser itself names the boundary of a form with files.
  const form = options.body instanceof FormData ? options.body : null;
  if (options.body !== undefined && !form) headers['content-type'] = 'application/json';
  const response = await fetch(path, {
    method,
    headers,
    credentials: 'same-origin',
    body: form ?? (options.body === undefined ? undefined : JSON.stringify(options.body)),
    signal: options.signal,
  });
  const text = response.status === 204 ? '' : await response.text();
  const data = parsed(text);
  if (!response.ok) throw refused(response.status, data);
  return data as T;
}

function parsed(text: string): unknown {
  try {
    return text ? JSON.parse(text) : null;
  } catch {
    return null;
  }
}

const closedListeners = new Set<(closed: Closed) => void>();

/** Tells `listener` each time the server answers that the portal is closed; returns how to stop. */
export function onClosed(listener: (closed: Closed) => void): () => void {
  closedListeners.add(listener);
  return () => void closedListeners.delete(listener);
}

/** The error of an answer; a 401 that names the sign-in page also sends the browser there, a closed portal is told. */
function refused(status: number, data: unknown): ApiError {
  if (status === 503 && isObject(data) && isObject(data.closed)) for (const listener of closedListeners) listener(data.closed as Closed);
  if (status === 401 && isObject(data) && typeof data.login === 'string') {
    window.location.assign(loginUrl(data.login, window.location.href));
  }
  return toApiError(status, data);
}

/** A file the server makes (a PDF, an export), with the errors of `request`: a plain link would show them as JSON. */
export async function requestFile(path: string): Promise<Blob> {
  const response = await fetch(path, { credentials: 'same-origin' });
  if (!response.ok) throw refused(response.status, parsed(await response.text()));
  return response.blob();
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : t('Something went wrong');
}

export type ApiState<T> = { data: T | null; error: ApiError | Error | null; loading: boolean; reload: () => void };

/** Loads `path` (null = nothing to load) and reloads when it changes. Keeps the last data while reloading. */
export function useApi<T>(path: string | null): ApiState<T> {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [loading, setLoading] = useState(path !== null);
  const [tick, setTick] = useState(0);

  useEffect(() => {
    if (path === null) return undefined;
    const controller = new AbortController();
    setLoading(true);
    request<T>(path, { signal: controller.signal })
      .then((next) => {
        setData(next);
        setError(null);
      })
      .catch((err: unknown) => {
        if (controller.signal.aborted) return;
        setError(err instanceof Error ? err : new Error(errorMessage(err)));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [path, tick]);

  const reload = useCallback(() => setTick((value) => value + 1), []);
  return { data, error, loading, reload };
}

// ---- Paths and query strings ----

export const orgApi = (org: string) => `/api/o/${encodeURIComponent(org)}`;
export const moduleApi = (org: string, module: string) => `${orgApi(org)}/m/${encodeURIComponent(module)}`;
export const recordApi = (org: string, module: string, id: string) => `${moduleApi(org, module)}/${encodeURIComponent(id)}`;
/** Where a stored file opens (images and PDFs) or downloads (everything else). */
export const fileUrl = (org: string, id: string) => `${orgApi(org)}/files/${encodeURIComponent(id)}`;

export type UploadTarget = { module: string; field: string };

/**
 * Uploads one file (`POST /api/o/:org/files`, multipart) and resolves with what a file field stores. With a
 * target, the server also checks the field's types and size. `onProgress` gets fractions 0..1. Uses
 * XMLHttpRequest because fetch cannot report upload progress.
 */
export function uploadFile(org: string, file: File, target: UploadTarget | null, onProgress?: (fraction: number) => void, signal?: AbortSignal): Promise<FileValue> {
  const query = target ? `?${new URLSearchParams(target).toString()}` : '';
  return uploadTo(`${orgApi(org)}/files${query}`, file, onProgress, signal);
}

/** The same for any address that takes the form part `file`. */
export function uploadTo(url: string, file: File, onProgress?: (fraction: number) => void, signal?: AbortSignal): Promise<FileValue> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('POST', url);
    xhr.setRequestHeader('accept', 'application/json');
    xhr.setRequestHeader('x-portal-request', '1');
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable && event.total > 0) onProgress?.(event.loaded / event.total);
    };
    xhr.onload = () => {
      const data = parsed(xhr.responseText);
      if (xhr.status >= 200 && xhr.status < 300) {
        onProgress?.(1);
        resolve(data as FileValue);
        return;
      }
      if (xhr.status === 413 && !isObject(data)) reject(new ApiError(413, t('This file is too large.')));
      else {
        const error = refused(xhr.status, data);
        reject(error.fields.file ? new ApiError(error.status, error.fields.file, error.fields, error.body) : error);
      }
    };
    xhr.onerror = () => reject(new Error(t('The upload failed. Check your connection and try again.')));
    xhr.onabort = () => reject(new DOMException(t('The upload was cancelled.'), 'AbortError'));
    signal?.addEventListener('abort', () => xhr.abort(), { once: true });
    const form = new FormData();
    form.append('file', file, file.name);
    xhr.send(form);
  });
}

export type ListQuery = {
  q?: string;
  filters?: Record<string, string>;
  sort?: Sort;
  page?: number;
  pageSize?: number;
  deleted?: boolean;
};

/** `q`, `f.<field>`, `sort`/`dir`, `page`/`pageSize` and `deleted=1`; empty values are left out. */
export function listQuery({ q, filters = {}, sort, page, pageSize, deleted }: ListQuery): string {
  const params = new URLSearchParams();
  const search = q?.trim();
  if (search) params.set('q', search);
  for (const [key, value] of Object.entries(filters)) if (value !== '') params.set(`f.${key}`, value);
  if (sort) {
    params.set('sort', sort.field);
    params.set('dir', sort.dir);
  }
  if (page !== undefined) params.set('page', String(page));
  if (pageSize !== undefined) params.set('pageSize', String(pageSize));
  if (deleted) params.set('deleted', '1');
  return params.toString();
}

/** The board reads only the search box and the filters. */
export function boardQuery(q: string, filters: Record<string, string>): string {
  return listQuery({ q, filters });
}

export function withQuery(path: string, query: string): string {
  return query ? `${path}?${query}` : path;
}

export const viewerTimeZone = (): string => Intl.DateTimeFormat().resolvedOptions().timeZone;

/** The viewer's local date as YYYY-MM-DD. */
export function localToday(now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

export function summaryPath(org: string, now = new Date()): string {
  const params = new URLSearchParams({ tz: viewerTimeZone(), today: localToday(now) });
  return `${orgApi(org)}/summary?${params.toString()}`;
}

/** How much waits on the pages of the menu: `{ section: count }`. */
export const waitingPath = (org: string, now = new Date()): string => `${orgApi(org)}/waiting?today=${localToday(now)}`;

export type EventsQuery = { q?: string; type?: string; source?: string; page: number; pageSize: number };

/** Logs: `q`, `type`, `source`, `page`, `pageSize`; empty values are left out. Newest first is the server's order. */
export function eventsQuery({ q, type, source, page, pageSize }: EventsQuery): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries({ q, type, source })) if (value?.trim()) params.set(key, value.trim());
  params.set('page', String(page));
  params.set('pageSize', String(pageSize));
  return params.toString();
}
