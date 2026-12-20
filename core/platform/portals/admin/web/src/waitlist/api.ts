/** What the waitlist pages ask the server. */
import { request, withQuery } from '@dashapp/platform-ui';
import { adminApi } from '../api.ts';

export type Open = { org: string; places: Array<{ id: string; name: string; city: string; date: string | null; note: string }> };
export type People = { waiting: number; told: number; skipped: number; failed: number };
export type Counts = {
  page: string;
  places: Array<{ id: string; name: string; city: string; status: string; date: string | null; target: number | null; people: People }>;
  cities: Array<{ key: string; city: string; people: People }>;
};
export type Waiting = { items: Array<{ email: string; name: string; status: string; error: string; at: string }>; total: number; pageSize: number };
/** A place, or a city without one. */
export type Target = { place: string; city: string; name: string };

export const publicPath = (org: string) => `/api/p/${encodeURIComponent(org)}/waitlist`;
/** The organization of `/waitlist/<organization>`; null elsewhere. */
export const waitlistOrg = (path: string) => /^\/waitlist\/([a-z0-9-]+)\/?$/.exec(path)?.[1] ?? null;

const base = (org: string) => `${adminApi(org)}/waitlist`;
export const countsPath = base;
export const peoplePath = (org: string, all: Record<string, string>) => withQuery(`${base(org)}/people`, new URLSearchParams(Object.entries(all).filter(([, v]) => v)).toString());
const post = <T>(path: string, body: unknown) => request<T>(path, { method: 'POST', body });
export const join = (org: string, body: unknown) => post<{ ok: true }>(publicPath(org), body);
export const launch = (org: string, body: unknown) => post<{ sent: number; left: number }>(`${base(org)}/launch`, body);
export const takeOff = (org: string, body: unknown) => post<void>(`${base(org)}/remove`, body);
