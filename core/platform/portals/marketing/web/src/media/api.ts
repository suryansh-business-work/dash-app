/** The media library on the server: files in folders, where each is used, and files from a web address. */
import { orgApi, request, uploadFile, type FileValue, type PortalRecord } from '@dashapp/platform-ui';
import { createRecord } from '../api.ts';

export type MediaFile = PortalRecord & { used: number };
export type Folder = { path: string; name: string; parent: string; files: number };
export type Library = {
  folder: string; folders: Folder[]; top: number; all: number; files: MediaFile[]; total: number; page: number; pageSize: number; tags: string[];
};
export type Used = { module: string; id: string; title: string | null; status: string | null };
export type MediaDetail = { file: PortalRecord; width: number | null; height: number | null; usedIn: Used[] };
export type BannerDetail = { banner: PortalRecord; address: string | null; usedIn: Used[] };
export type Ask = { folder: string; everywhere: boolean; kind: string; tag: string; q: string; page: number };
export type Wanted = { url: string; name: string; folder: string; kind: string; tags: string[]; altText: string };

const base = (org: string) => `${orgApi(org)}/media`;
const post = <T>(org: string, part: string, body: unknown) => request<T>(`${base(org)}/${part}`, { method: 'POST', body });
export const libraryPath = (org: string, { page, everywhere, ...a }: Ask) =>
  `${base(org)}/library?${new URLSearchParams({ ...a, everywhere: String(everywhere), page: String(page) }).toString()}`;
export const filePath = (org: string, id: string) => `${base(org)}/${encodeURIComponent(id)}/detail`;
export const bannerPath = (org: string, id: string) => `${orgApi(org)}/banners/${encodeURIComponent(id)}/detail`;
export const makeFolder = (org: string, path: string) => post<{ path: string }>(org, 'folders', { path });
export const moveFolder = (org: string, from: string, path: string) => post<{ path: string; files: number }>(org, 'folders/move', { from, path });
export const removeFolder = (org: string, path: string) => post<{ path: string; files: number }>(org, 'folders/remove', { path });
export const moveFiles = (org: string, ids: string[], folder: string) => post<{ moved: number }>(org, 'move', { ids, folder });
export const removeFiles = (org: string, ids: string[]) => post<{ deleted: number }>(org, 'remove', { ids });
export const importFile = (org: string, body: Wanted) => post<{ file: PortalRecord }>(org, 'import', body);

/** Uploads a file into the media library; its record. */
export async function addFile(org: string, file: File, folder: string, onPart?: (part: number) => void): Promise<PortalRecord> {
  const value = await uploadFile(org, file, { module: 'media', field: 'file' }, onPart);
  const kind = value.mime === 'application/pdf' ? 'document' : 'photo';
  return createRecord(org, 'media', { name: file.name.slice(0, 80), kind, file: value as never, folder: folder || null, tags: [] });
}

/** The stored file of a record; a video has none, it has an address. */
export const stored = (r: PortalRecord): FileValue | null => (r.values.file as unknown as FileValue | null | undefined) ?? null;
/** `Brand` and `Logos` make `Brand/Logos`; the top is ''. */
export const join = (...parts: string[]): string => parts.map((p) => p.trim()).filter(Boolean).join('/');
