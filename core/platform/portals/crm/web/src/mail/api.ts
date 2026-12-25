/** The Mail page's calls (`/api/o/:org/crm/mail`) and their shapes. */
import { request } from '@dashapp/platform-ui';
import { crmPath, filterQuery } from '../api.ts';

const enc = encodeURIComponent;

export type Mailbox = { id: string; name: string; account: string; changes: boolean; problem: string | null };
export type Mailboxes = { mailboxes: Mailbox[]; canManage: boolean };
export type ThreadRow = { id: string; subject: string | null; people: string[]; count: number; snippet: string | null; at: number | null; unread: boolean; starred: boolean };
export type ThreadPage = { items: ThreadRow[]; next: string };
export type MailFile = { id: string; name: string; type: string; size: number };
export type MailMessage = {
  id: string; from: { name: string; address: string }; to: string[]; cc: string[]; at: number; text: string; unread: boolean; starred: boolean; files: MailFile[];
};
export type Talk = { id: string; subject: string; messages: MailMessage[]; leads: { id: string; name: string; email: string }[] };
export type Change = 'read' | 'unread' | 'star' | 'unstar' | 'archive' | 'inbox' | 'bin' | 'restore';

export const mailPath = (org: string) => `${crmPath(org)}/mail`;
const boxPath = (org: string, box: string) => `${mailPath(org)}/${enc(box)}`;
const threadPath = (org: string, box: string, id: string) => `${boxPath(org, box)}/threads/${enc(id)}`;

export const loadThreads = (org: string, box: string, ask: { folder: string; search: string; next?: string }) =>
  request<ThreadPage>(`${boxPath(org, box)}${filterQuery(ask)}`);
export const loadTalk = (org: string, box: string, id: string) => request<Talk>(threadPath(org, box, id));
export const changeThread = (org: string, box: string, id: string, what: Change) =>
  request<{ ok: boolean }>(threadPath(org, box, id), { method: 'POST', body: { what } });
export const fileUrl = (org: string, box: string, mail: string, f: MailFile) => `${boxPath(org, box)}/file${filterQuery({ mail, file: f.id, name: f.name })}`;
