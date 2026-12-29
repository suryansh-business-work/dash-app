/** What the Uploads server answers, where to ask, and how kinds, people and portals are named on the pages. */
import { canManage, orgApi, usePortal, type Session } from '@dashapp/platform-ui';

export type Kind = 'image' | 'video' | 'audio' | 'document' | 'archive';
export type Visibility = 'private' | 'team' | 'public';

export type FileRow = {
  id: string;
  /** `uploads` for the library; else the portal that keeps it. */
  portal: string;
  name: string;
  mime: string;
  kind: Kind;
  size: number;
  width: number | null;
  height: number | null;
  version: number;
  folder: string | null;
  /** Null at the top level. */
  folderPath: string | null;
  visibility: Visibility;
  publicUntil: string | null;
  note: string | null;
  owner: string;
  sender: string | null;
  source: string;
  module: string | null;
  field: string | null;
  record: string | null;
  /** Where another portal keeps it; null for the library's own. */
  url: string | null;
  previews: boolean;
  createdAt: string;
  updatedAt: string;
  deletedAt: string | null;
  deletedBy: string | null;
  deleteReason: string | null;
  downloads: number;
  canChange: boolean;
};
export type Names = Record<string, string>;
export type FilePage = { rows: FileRow[]; total: number; people: Names };
export type FileVersion = { n: number; mime: string; size: number; width: number | null; height: number | null; at: string; by: string };
export type HistoryEntry = { action: string; by: string; detail: string | null; reason: string | null; at: string };
/** `publicUntil`: the day the public address stops; `publicOpens`: how often that address was opened. */
/** `drive`: its copy in Google Drive, null when it has none and none was tried; `current` is false while the newest version is not there. */
export type DriveCopy = { current: boolean; link: string; at: string | null; error: string };
export type FileDetail = FileRow & { drive?: DriveCopy | null; publicUrl: string | null; publicOpens: number; versions: FileVersion[]; copies: FileRow[]; history: HistoryEntry[]; people: Names };
export type SavedFile = FileRow & { sameAs: { id: string; name: string } | null };

export type Folder = { id: string; name: string; parent: string | null; createdBy: string; createdAt: string; files: number; canChange: boolean };
/** Another portal's files, by the list they hang on (null: no record holds them yet). */
export type Place = { portal: string; files: number; bytes: number; modules: { module: string | null; files: number; bytes: number }[] };
export type Folders = { items: Folder[]; top: number; portals: Place[] };
export type BulkResult = { done: number; failed: { id: string; error: string }[] };

export type Part = { key: string; files: number; bytes: number };
export type Storage = {
  days: number; everyone: boolean; files: number; bytes: number; library: { files: number; bytes: number }; trash: { files: number; bytes: number };
  used: number; limit: number; portals: Part[]; kinds: Part[]; people: Part[]; sources: Part[]; names: Names; growth: { day: string; files: number; bytes: number }[]; largest: FileRow[];
};

export type RuleValues = Record<string, unknown>;
export type SurfaceRules = { surface: string; label: string; values: RuleValues; id: string | null; version: number };
export type Preset = { id: string; version: number; name: string; width: number; height: number; active: boolean };
export type RulesView = { surfaces: SurfaceRules[]; ceilings: Record<string, number>; presets: Preset[] };

export type UploadLink = {
  id: string; title: string; message: string; folder: string | null; folderPath: string | null; visibility: Visibility; kinds: Kind[]; maxFiles: number; maxMb: number;
  askName: boolean; expiresAt: string; files: number; bytes: number; createdBy: string; createdAt: string; lastAt: string | null; status: 'active' | 'full' | 'expired' | 'revoked';
};

export const LIBRARY = 'uploads';
export const KINDS: readonly { value: Kind; label: string; many: string }[] = [
  { value: 'image', label: 'Image', many: 'Images' },
  { value: 'video', label: 'Video', many: 'Videos' },
  { value: 'audio', label: 'Audio', many: 'Audio' },
  { value: 'document', label: 'Document', many: 'Documents' },
  { value: 'archive', label: 'Archive', many: 'Archives' },
];
export const VISIBILITIES: readonly { value: Visibility; label: string; hint: string }[] = [
  { value: 'team', label: 'Team', hint: 'Everyone in the organization who opens Uploads' },
  { value: 'private', label: 'Only me', hint: 'You and the organization’s admins' },
  { value: 'public', label: 'Public link', hint: 'Anyone who has the file’s link, for 30 days unless you choose another time' },
];
export const SOURCES: readonly { value: string; label: string }[] = [
  { value: 'upload', label: 'Uploaded here' },
  { value: 'link', label: 'Through an upload link' },
  { value: 'import', label: 'Imported from a link' },
  { value: 'edit', label: 'Copy from the picture tools' },
  { value: 'portal', label: 'Added in another portal' },
];
/** Who the history names when nobody did it. */
const SYSTEM = 'system@uploads';
export const PRIVATE_FIELDS = 'Files in fields a portal keeps private (an identity document, a salary slip) never show here.';

export const kindLabel = (kind: string) => KINDS.find((k) => k.value === kind)?.label ?? kind;
export const visibilityLabel = (v: string) => VISIBILITIES.find((x) => x.value === v)?.label ?? v;
export const sourceLabel = (source: string) => SOURCES.find((s) => s.value === source)?.label ?? source;
export const nameOf = (names: Names, email: string) => (email === SYSTEM ? 'Uploads, by itself' : names[email] ?? email);
/** `sales-orders` as people read it: "Sales orders". */
export const listName = (id: string) => `${id.slice(0, 1).toUpperCase()}${id.slice(1).replaceAll('-', ' ')}`;
export const portalName = (session: Session, id: string) => (id === LIBRARY ? 'Library' : session.apps.find((a) => a.id === id)?.name ?? id);
export const libraryApi = (org: string, path: string) => `${orgApi(org)}/library${path}`;
export const fileApi = (org: string, id: string, rest = '') => libraryApi(org, `/files/${encodeURIComponent(id)}${rest}`);
/** Where the bytes of a file are, to show or (with `download=1`) to save it. */
export const contentUrl = (org: string, f: Pick<FileRow, 'id' | 'url'>) => f.url ?? fileApi(org, f.id, '/content');
export const sidesOf = (f: { width: number | null; height: number | null }) => (f.width && f.height ? `${f.width} × ${f.height}` : '');

/** The same, for a person who looks at the file itself: its history says who did. */
export const openUrl = (org: string, f: Pick<FileRow, 'id' | 'url'>) => f.url ?? fileApi(org, f.id, '/content?open=1');

/** The open organization's library: its paths, who is signed in, and what they may do. */
export function useLibrary() {
  const { session, org } = usePortal();
  return { session, org: org.slug, admin: canManage(session, org), me: session.user.email };
}

/** "Moved 3 files", and why the others were not. */
export function bulkText(done: string, result: BulkResult): string {
  const said = `${done} ${result.done} ${result.done === 1 ? 'file' : 'files'}.`;
  return result.failed.length ? `${said} ${result.failed.length} not changed: ${result.failed[0]!.error}` : said;
}
