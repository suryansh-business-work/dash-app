/** The organization's Google Drive, as Integrations reads it for the media library. */
import { orgApi, request, rules, y } from '@dashapp/platform-ui';

export type DriveFile = {
  id: string; name: string; kind: string; mime: string; size: number | null; modifiedAt: string | null; createdAt: string | null; owners: string[];
  link: string | null; thumbnail: string | null; shared: boolean; canShare: boolean; width: number | null; height: number | null; durationMs: number | null;
};
export type Listing = { files: DriveFile[]; nextPageToken: string; incomplete: boolean };
export type Check = { id: string; ok: boolean; text: string };
export type Status = {
  connected: boolean; error?: string; email?: string; name?: string; access?: 'own' | 'read' | 'manage'; folder?: string; canBrowse?: boolean; canShare?: boolean;
  storage?: { limit: number | null; usage: number | null; drive: number | null; trash: number | null }; percentUsed?: number | null; checks: Check[];
};
export type Permission = { id: string; type: string; role: string; email: string | null; domain: string | null; name: string | null };
export type Count = {
  files: number; totalBytes: number; truncated: boolean; byKind: { kind: string; count: number; bytes: number }[];
  duplicates: { groups: { size: number; wasted: number; files: { id: string; name: string; link: string | null }[] }[]; wastedBytes: number };
};
export type Took = { took: number; files: { file: string; ok: boolean; media?: string; name?: string; error?: string }[] };
export type Browse = { search: string; kind: string; folder: string; drive: string; pageToken: string };

const base = (org: string) => `${orgApi(org)}/drive`;
export const statusPath = (org: string) => `${base(org)}/status`;
export const drivesPath = (org: string) => `${base(org)}/drives`;
export const filesPath = (org: string, b: Browse) => `${base(org)}/files?${new URLSearchParams(b).toString()}`;
export const permissionsPath = (org: string, file: string) => `${base(org)}/files/${encodeURIComponent(file)}/permissions`;
export const share = (org: string, file: string, body: unknown) => request<{ permission: Permission }>(permissionsPath(org, file), { method: 'POST', body });
export const unshare = (org: string, file: string, permission: string) =>
  request<{ removed: boolean }>(`${permissionsPath(org, file)}/${encodeURIComponent(permission)}`, { method: 'DELETE' });
export const take = (org: string, body: { files: string[]; folder: string; kind: string; tags: string[] }) => request<Took>(`${base(org)}/import`, { method: 'POST', body });
export const count = (org: string, folder: string) => request<Count>(`${base(org)}/scan`, { method: 'POST', body: { folder } });

export const KINDS: Record<string, string> = { '': 'Any kind', image: 'Pictures', video: 'Videos', audio: 'Recordings', pdf: 'PDFs', folder: 'Folders' };
export const ROLES: Record<string, string> = { reader: 'Can view', commenter: 'Can comment', writer: 'Can edit', owner: 'Owner' };
export const WHO: Record<string, string> = { user: 'A person', group: 'A group', domain: 'Everybody of a domain', anyone: 'Anyone with the link' };
export const ACCESS: Record<string, string> = { own: 'Only files made through the connection', read: 'The whole Drive, read only', manage: 'The whole Drive, sharing too' };
/** Files the library takes: pictures and PDFs. */
export const takes = (f: DriveFile): boolean => f.kind === 'pdf' || /^image\/(png|jpeg|webp|gif)$/.test(f.mime);

const emailed = (to: unknown) => to === 'user' || to === 'group';
export const shareSchema = y.object({
  type: y.string().required('Pick who to share with'),
  role: y.string().required('Pick what they may do'),
  email: rules.email().when('type', ([to], plain) => (emailed(to) ? plain.required('Give an email address') : plain)),
  domain: rules.text(253).when('type', ([to], plain) => (to === 'domain'
    ? plain.required('Write the domain like example.com').matches(/^([a-z0-9-]+\.)+[a-z]{2,}$/i, 'Write the domain like example.com')
    : plain)),
  notify: y.boolean().default(false),
});
const KEEPS = /^[^/]{1,60}(\/[^/]{1,60}){0,4}$/;
export const takeSchema = y.object({
  folder: rules.text(310).test('folder', 'Folders go at most five deep, each name under 60 characters', (v) => !v || KEEPS.test(v.trim())),
  kind: y.string().default(''),
});
