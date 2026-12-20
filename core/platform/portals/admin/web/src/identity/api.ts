/** What the pages for identity documents ask the server. */
import { request, withQuery } from '@dashapp/platform-ui';
import { adminApi } from '../api.ts';

export type Kind = { key: string; label: string; on: boolean; hint: string; number: 'none' | 'last' | 'full'; format: string; file: boolean; expires: boolean };
export type Paper = {
  id: string; version: number; person: string; kind: string; label: string; status: string; number: string; full: boolean; nameOn: string; expiresOn: string; expired: boolean;
  files: Array<{ id: string; name: string; mime: string; size: number }>;
  note: string; dueOn: string; late: boolean; askedBy: string; sentBy: string; sentAt: string | null; reason: string; reviewedBy: string; reviewedAt: string | null; canSend: boolean;
};
export type Mine = { ready: boolean; intro: string; items: Array<{ kind: Kind; document: Paper | null }>; left: number; perDay: number };
export type Papers = { items: Array<Paper & { name: string }>; total: number; pageSize: number; todo: number };
export type Line = { id: string; at: string; by: string; person: string; document: string; label: string; what: string; text: string };
export type Lines = { items: Line[]; total: number; pageSize: number };
export type One = Paper & { name: string; sameName: boolean | null; canReview: boolean; history: Line[] };
export type Settings = { ready: boolean; intro: string; kinds: Kind[]; perDay: number; version: number };
export type Asked = { asked: number; skipped: Array<{ person: string; label: string; why: string }> };

const base = (org: string) => `${adminApi(org)}/identity`;
const query = (path: string, all: Record<string, string>) => withQuery(path, new URLSearchParams(Object.entries(all).filter(([, v]) => v)).toString());
export const minePath = (org: string) => `${base(org)}/mine`;
export const papersPath = (org: string, all: Record<string, string>) => query(base(org), all);
export const logPath = (org: string, all: Record<string, string>) => query(`${base(org)}/log`, all);
export const settingsPath = (org: string) => `${base(org)}/settings`;
export const paperPath = (org: string, id: string) => `${base(org)}/documents/${encodeURIComponent(id)}`;
export const filePath = (org: string, id: string) => `${base(org)}/files/${encodeURIComponent(id)}`;

const post = <T>(path: string, body?: unknown) => request<T>(path, { method: 'POST', body });
export const saveSettings = (org: string, body: unknown) => request<Settings>(settingsPath(org), { method: 'PUT', body });
export const askPeople = (org: string, body: unknown) => post<Asked>(`${base(org)}/ask`, body);
export const sendPaper = (org: string, body: unknown) => post<Paper>(`${base(org)}/send`, body);
export const decide = (org: string, id: string, body: { action: string; text?: string; version: number }) => post<One>(paperPath(org, id), body);
export const fullNumber = async (org: string, id: string) => (await post<{ number: string }>(`${paperPath(org, id)}/number`)).number;

/** Sends a file in pieces (a request of the API may hold 256 KB); its id. */
export async function sendFile(org: string, file: File): Promise<string> {
  const { id, partBytes } = await post<{ id: string; partBytes: number }>(`${base(org)}/files`, { name: file.name, size: file.size });
  for (let at = 0, n = 0; at < file.size; at += partBytes, n += 1) {
    const sent = await fetch(`${filePath(org, id)}/${n}`, {
      method: 'POST', headers: { 'content-type': 'application/octet-stream', 'x-portal-request': '1' }, credentials: 'same-origin', body: file.slice(at, at + partBytes),
    });
    if (!sent.ok) {
      const answer = (await sent.json().catch(() => null)) as { fields?: { files?: string } } | null;
      throw new Error(answer?.fields?.files ?? 'The file could not be sent. Try again.');
    }
  }
  return id;
}
