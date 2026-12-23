/** The people of the social accounts on the server, messages to them, and reading a follower file the network gives. */
import { orgApi, request, rules, y } from '@dashapp/platform-ui';

export type Reach = 'now' | 'by_hand' | 'none';
export type Follower = {
  id: string; rev: number; connection: string; network: string; person: string; handle: string; name: string; picture: string; url: string;
  sources: string[]; state: 'following' | 'left'; followedAt: number | null; leftAt: number | null; doNotMessage: boolean;
  lastMessaged: number; messagesSent: number; chat: string | null; reach: Reach; reason: string; windowClosesAt: string | null;
  account: string | null; limit: number;
};
export type FollowerAccount = {
  connection: string; network: string; name: string; picture: string; followers: number | null; listed: number; reachable: number;
  left30Days: number; canMessage: boolean; lastFile: FileRead | null;
};
export type Followers = { followers: Follower[]; total: number; pageSize: number; counts: Partial<Record<Reach, number>>; accounts: FollowerAccount[] };
export type FileRead = { id: string; connection: string; network: string; fileName: string; found: number; added: number; returned: number; left: number; skipped: number; by: string; createdAt: string };
export type Note = {
  id: string; follower: string; connection: string; network: string; handle: string; name: string; text: string; way: 'direct' | 'bulk' | 'by_hand';
  status: 'queued' | 'sent' | 'failed' | 'skipped' | 'cancelled'; reason: string; reasonText: string | null; error: string; batch: string | null;
  dueAt: string | null; finishedAt: string | null; sender: string; createdAt: string;
};
export type Notes = { messages: Note[]; total: number; pageSize: number };
export type Settings = { bulkEnabled: boolean; bulkMax: number; bulkGapSeconds: number; personGapDays: number; accountDailyLimit: number };
export type Person = { handle: string; name: string; url: string; followedAt: string };
export type BulkResult = { batch: string | null; queued: number; leftOut: { reason: string; count: number; text: string }[]; dryRun: boolean; minutes: number };

const base = (org: string) => `${orgApi(org)}/social/followers`;
export const followersPath = (org: string, q: Record<string, string>) => `${base(org)}?${new URLSearchParams(q).toString()}`;
export const notesPath = (org: string, q: Record<string, string>) => `${base(org)}/messages?${new URLSearchParams(q).toString()}`;
export const readsPath = (org: string) => `${base(org)}/imports`;
export const settingsPath = (org: string) => `${base(org)}/settings`;
const post = <T>(path: string, body: unknown) => request<T>(path, { method: 'POST', body });
export const importFollowers = (org: string, body: { account: string; fileName: string; people: Person[]; replace: boolean }) => post<FileRead>(`${base(org)}/import`, body);
export const messageOne = (org: string, id: string, text: string) => post<{ message: Note }>(`${base(org)}/${encodeURIComponent(id)}/message`, { text });
export const byHand = (org: string, id: string, text: string) => post<{ message: Note; profile: string }>(`${base(org)}/${encodeURIComponent(id)}/by-hand`, { text });
export const markFollower = (org: string, id: string, doNotMessage: boolean) => post<Follower>(`${base(org)}/${encodeURIComponent(id)}`, { doNotMessage });
export const messageMany = (org: string, body: { ids: string[]; text: string; dryRun: boolean }) => post<BulkResult>(`${base(org)}/bulk`, body);
export const cancelBatch = (org: string, batch: string) => post<{ cancelled: number }>(`${base(org)}/batches/${encodeURIComponent(batch)}/cancel`, {});
export const saveSettings = (org: string, s: Settings) => request<Settings>(settingsPath(org), { method: 'PUT', body: s });

export const REACH: Record<Reach, string> = { now: 'Can be written to now', by_hand: 'Write by hand', none: 'Cannot be written to' };
export const WAYS: Record<string, string> = { direct: 'One message', bulk: 'Message to many', by_hand: 'By hand' };
export const REASONS: Record<string, string> = {
  ready: 'Ready', never_wrote: 'Never wrote', window_closed: 'Window closed', account_not_ready: 'Account not ready', opted_out: 'Wants no automatic messages',
  do_not_message: 'Do not message', left: 'Left', too_soon: 'Messaged too recently', already_queued: 'Already waiting', daily_limit: 'Daily limit reached',
  switched_off: 'Switched off', refused: 'Refused', gone: 'Not on the list',
};

const handleOf = (s: string): string => s.trim().replace(/\/+$/, '').split('/').pop()!.replace(/^@/, '');
const person = (handle: string, name = '', url = '', followedAt = ''): Person => ({ handle: handleOf(handle || url), name, url, followedAt });

/** One CSV line into its cells; quotes may hold commas. */
function cells(line: string): string[] {
  const out: string[] = [];
  let cell = '';
  let quoted = false;
  for (const c of line) {
    if (c === '"') quoted = !quoted;
    else if (c === ',' && !quoted) {
      out.push(cell.trim());
      cell = '';
    } else cell += c;
  }
  out.push(cell.trim());
  return out;
}

type Entry = { value?: string; href?: string; timestamp?: number };
type Item = { string_list_data?: Entry[]; title?: string; username?: string; handle?: string; name?: string; url?: string };

/**
 * The people of a follower file: the network's own download (JSON with `string_list_data`), a JSON list, a CSV with a
 * username or handle column (name, url and followed columns are read too), or one handle or profile address a line.
 */
export function readPeople(text: string): Person[] {
  const body = text.trim();
  if (!body) return [];
  if (body.startsWith('[') || body.startsWith('{')) {
    const parsed = JSON.parse(body) as Item[] | Record<string, Item[]>;
    const items = Array.isArray(parsed) ? parsed : Object.values(parsed).find(Array.isArray) ?? [];
    return items.map((i) => {
      const e = i.string_list_data?.[0];
      const at = e?.timestamp ? new Date(e.timestamp * 1000).toISOString() : '';
      return person(e?.value ?? i.username ?? i.handle ?? i.title ?? '', i.name ?? '', e?.href ?? i.url ?? '', at);
    }).filter((p) => p.handle);
  }
  const lines = body.split(/\r?\n/).filter((l) => l.trim());
  const head = cells(lines[0]).map((h) => h.toLowerCase());
  const col = (...names: string[]) => head.findIndex((h) => names.includes(h));
  const who = col('username', 'handle', 'user', 'account');
  if (who < 0) return lines.map((l) => person(cells(l)[0]));
  const [name, url, at] = [col('name', 'full name'), col('url', 'profile', 'link'), col('followed', 'followed at', 'date')];
  const pick = (row: string[], i: number) => (i < 0 ? '' : row[i] ?? '');
  return lines.slice(1).map((l) => {
    const row = cells(l);
    return person(row[who], pick(row, name), pick(row, url), pick(row, at));
  }).filter((p) => p.handle);
}

export const importSchema = y.object({
  account: y.string().required('Pick the account the file is of'),
  fileName: y.string().default(''),
  people: y.array().of(y.object({ handle: y.string().required(), name: y.string().default(''), url: y.string().default(''), followedAt: y.string().default('') }))
    .default([]).min(1, 'Pick a file that names at least one person').max(20_000, 'A file may name at most 20,000 people'),
  replace: y.boolean().default(false),
});
export const messageSchema = (limit: number) => y.object({ text: rules.text(limit).required('Write the message') });
export const bulkSchema = y.object({ text: rules.text(1000).required('Write the message'), dryRun: y.boolean().default(false) });
export const settingsSchema = y.object({
  bulkEnabled: y.boolean().default(false),
  bulkMax: rules.whole(1, 500, 'From 1 to 500'),
  bulkGapSeconds: rules.whole(5, 3600, 'From 5 to 3600 seconds'),
  personGapDays: rules.whole(0, 365, 'From 0 to 365 days'),
  accountDailyLimit: rules.whole(1, 1000, 'From 1 to 1000'),
});
