/** The Admin portal's own API (`/api/o/:org/admin/...`), the module API it also uses, and the shapes they answer with. */
import { moduleApi, orgApi, recordApi, request, withQuery, type FileValue, type PortalRecord, type RecordPage, type RecordValues, type RefLink, type TableQuery } from '@dashapp/platform-ui';

export const adminApi = (org: string) => `${orgApi(org)}/admin`;

// ---- Values ----

export const str = (v: unknown): string => (typeof v === 'string' ? v : '');
export const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
export const bool = (v: unknown): boolean => v === true;
export const list = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []);
export const files = (v: unknown): FileValue[] => (Array.isArray(v) ? (v as FileValue[]) : v && typeof v === 'object' ? [v as FileValue] : []);

/** A JSON object stored in a long-text field; empty when absent or broken. */
export function jsonObject<T extends object>(raw: unknown): Partial<T> {
  if (typeof raw !== 'string' || !raw.trim()) return {};
  try {
    const v: unknown = JSON.parse(raw);
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Partial<T>) : {};
  } catch {
    return {};
  }
}

// ---- Tables paged by the server ----

/**
 * A DataTable's query as this portal's lists read it: the words, the page, the choices of a column with a comma between, and
 * the days of a date column as `from` and `to`. What is empty is left out.
 */
export function tableParams({ search, page, pageSize, filters }: TableQuery): string {
  const all: Record<string, string> = { q: search.trim() };
  for (const { field, op, value = '', values = [] } of filters) {
    if (op === 'between') [all.from, all.to] = values as [string, string];
    else if (op === 'gte') all.from = value;
    else if (op === 'lte') all.to = value;
    else all[field] = op === 'in' ? values.join(',') : value;
  }
  return new URLSearchParams([...Object.entries(all).filter(([, v]) => v), ['page', String(page)], ['pageSize', String(pageSize)]]).toString();
}

// ---- Module records (the engine's module API) ----

/** Every record of a module the page needs at once (up to 100, in `sort` order). */
export const allPath = (org: string, module: string, sort = 'createdAt', dir: 'asc' | 'desc' = 'asc') =>
  withQuery(moduleApi(org, module), `sort=${encodeURIComponent(sort)}&dir=${dir}&page=1&pageSize=100`);
export type Page = RecordPage;

export const createRecord = (org: string, module: string, values: RecordValues) =>
  request<PortalRecord>(moduleApi(org, module), { method: 'POST', body: { values } });
export const updateRecord = (org: string, module: string, record: PortalRecord, values: RecordValues) =>
  request<PortalRecord>(recordApi(org, module, record.id), { method: 'PUT', body: { values: { ...record.values, ...values }, version: record.version } });
export const deleteRecord = (org: string, module: string, record: PortalRecord) =>
  request<null>(withQuery(recordApi(org, module, record.id), `version=${record.version}`), { method: 'DELETE' });

// ---- Roles ----

export type Level = 'none' | 'view' | 'edit' | 'manage';
export const LEVELS: Array<{ value: Level; label: string; hint: string }> = [
  { value: 'none', label: 'No access', hint: 'The portal stays closed' },
  { value: 'view', label: 'View', hint: 'Read records and dashboards' },
  { value: 'edit', label: 'Edit', hint: 'Add and change records' },
  { value: 'manage', label: 'Manage', hint: 'Everything, including deleting and settings. In HR and Legal: runs the whole portal like an owner or admin, and is a plain member everywhere else.' },
];
export type Matrix = Record<string, Level>;

const rolePath = (org: string, id: string) => `${adminApi(org)}/roles/${encodeURIComponent(id)}`;
/** A reason nobody has to give: left out when empty. */
const maybe = (reason: string) => reason.trim() || undefined;
export const savePermissions = (org: string, role: PortalRecord, permissions: Matrix, reason: string) =>
  request<PortalRecord>(`${rolePath(org, role.id)}/permissions`, { method: 'PUT', body: { permissions, version: role.version, reason: maybe(reason) } });
/** A role's name, key, description and status go through the Admin API (permissions through `savePermissions`). `copy`: the role whose permissions a new one starts with. */
export const createRole = (org: string, values: RecordValues, copy?: string) =>
  request<PortalRecord>(`${adminApi(org)}/roles`, { method: 'POST', body: { values, copy } });
export const updateRole = (org: string, role: PortalRecord, values: RecordValues) =>
  request<PortalRecord>(rolePath(org, role.id), { method: 'PUT', body: { values, version: role.version } });
export const deleteRole = (org: string, role: PortalRecord, reason: string) =>
  request<null>(withQuery(rolePath(org, role.id), new URLSearchParams({ version: String(role.version), ...(maybe(reason) && { reason }) }).toString()), { method: 'DELETE' });
/** Who holds a role, and everything that changed about it. */
export type RoleAbout = {
  holders: Array<{ email: string; name: string; status: PersonStatus }>;
  history: Array<{ id: string; at: string; action: string; by: string; reason: string | null; changes: Move[] }>;
};
export const roleAboutPath = (org: string, id: string) => `${rolePath(org, id)}/about`;

/** The stored matrix of a role, keeping only real levels. */
export function matrixOf(record: PortalRecord): Matrix {
  const raw = jsonObject<Record<string, unknown>>(record.values.permissions);
  const out: Matrix = {};
  for (const [portal, level] of Object.entries(raw)) {
    if (level === 'view' || level === 'edit' || level === 'manage') out[portal] = level;
  }
  return out;
}

// ---- Approvals ----

export type Decision = 'approve' | 'deny';
export const decideApproval = (org: string, approval: PortalRecord, decision: Decision, notes: string) =>
  request<PortalRecord>(`${adminApi(org)}/approvals/${encodeURIComponent(approval.id)}/decide`, {
    method: 'POST',
    body: { decision, notes: notes.trim() || null, version: approval.version },
  });

export const raiseApproval = (org: string, values: RecordValues) => request<PortalRecord>(`${adminApi(org)}/approvals`, { method: 'POST', body: { values } });
export const withdrawApproval = (org: string, approval: PortalRecord) =>
  request<PortalRecord>(`${adminApi(org)}/approvals/${encodeURIComponent(approval.id)}/withdraw`, { method: 'POST', body: { version: approval.version } });

/** Takes back a change of access that was approved for a later day. */
export const cancelAccess = (org: string, id: string, reason: string) =>
  request<PortalRecord>(`${adminApi(org)}/approvals/${encodeURIComponent(id)}/cancel-access`, { method: 'POST', body: { reason } });

/** `Label: value` lines of a request's details, in order; a line without a colon is a value with no label. */
export function details(raw: unknown): Array<[string, string]> {
  return str(raw)
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => {
      const at = l.indexOf(':');
      return at < 0 ? ['', l] : [l.slice(0, at).trim(), l.slice(at + 1).trim()];
    });
}

// ---- People ----

export type Role = 'owner' | 'admin' | 'member';
export type PersonStatus = 'active' | 'invited' | 'suspended' | 'left';
export type ChangeAction = 'invite' | 'access' | 'remove' | 'suspend' | 'restore';
/** A change of someone's access: asked here, applied by DashApp. */
export type Change = {
  id: string; version: number; createdAt: string; email: string; action: ChangeAction; status: string; role?: string | null; portals?: string[] | null;
  oldRole?: string | null; oldPortals?: string[] | null; reason: string; requestedBy: string; response?: string | null;
};
/** One line of the members list. The optional part is only sent to owners and admins (and about yourself). */
export type Person = {
  email: string; name: string; role: string; status: PersonStatus; jobTitle: string | null; photo: FileValue | null;
  department: RefLink | null; location: RefLink | null;
  portals?: string[]; phone?: string | null; roles?: string[]; joinedOn?: string | null; lastSeen?: string | null; issues?: string[]; waiting?: Change | null;
};
export type PersonDetail = Person & {
  full: boolean; profile?: PortalRecord | null; access?: Record<string, Level>; changes?: Change[];
  can?: { contact: boolean; work: boolean; access: boolean; why: string | null };
};
/** What moved: the values before and after, or only that a private field changed. */
export type Move = { field: string; before?: string | null; after?: string | null; private?: boolean };
export type HistoryLine = { id: string; at: string; action: string; step: string; by: string; reason: string | null; changes: Move[] };
export type AccessAsk = { action: ChangeAction; email: string; name?: string; role?: string; portals?: string[]; reason: string };

export const membersPath = (org: string) => `${adminApi(org)}/members`;
export const memberPath = (org: string, email: string) => `${membersPath(org)}/${encodeURIComponent(email)}`;
export const memberHistoryPath = (org: string, email: string) => `${memberPath(org, email)}/history`;
/** The days of the last year someone used DashApp (`YYYY-MM-DD`, oldest first). */
export type Year = { from: string; to: string; days: string[] };
export const activityPath = (org: string, email: string) => `${memberPath(org, email)}/activity`;
/** Points given to someone or taken from them. `was`: what it was before each correction. `removed`: it no longer counts. */
export type Entry = {
  id: string; number: string; points: number; reason: string; by: string; at: string;
  was: Array<{ points: number; reason: string; by: string; at: string }>;
  removed: { at: string; by: string; reason: string } | null;
  appeal: { number: string; status: string; note: string } | null;
};
/** The health of an account: `base` and the points that count (`sum`) make the score, 0 to `base`. */
export type Health = { email: string; base: number; sum: number; score: number; band: 'good' | 'fair' | 'low'; items: Entry[] };
export const healthPath = (org: string, email: string) => `${memberPath(org, email)}/health`;
/** Gives or takes points, or corrects the entry `id`. */
export const changePoints = (org: string, email: string, id: string | null, change: { points: number; reason: string }) =>
  request<Health>(id ? `${healthPath(org, email)}/${id}` : healthPath(org, email), { method: id ? 'PUT' : 'POST', body: change });
export const removePoints = (org: string, email: string, id: string, reason: string) => request<Health>(`${healthPath(org, email)}/${id}/remove`, { method: 'POST', body: { reason } });
export type MapCity = { label: string; count: number; lat: number | null; lon: number | null };
/** Who joined, left and was active in a period, next to the one before it. `active`: different people. */
export type MemberStats = {
  from: string; to: string; days: string[]; members: number; undated: number; joined: number; left: number; active: number; activeToday: number;
  previous: { joined: number; left: number; active: number };
  trend: { joined: number[]; left: number[]; active: number[] };
  cities: Array<{ label: string; count: number }>;
  /** The same cities with the point of the place of the organization that is in each, when it has one. */
  map: MapCity[];
  targets: { members: number | null; active: number | null };
};
export const memberStatsPath = (org: string, days: number) => `${adminApi(org)}/member-stats?days=${days}`;
/** The live board for one city, an earlier day, or both; in the time zone of this browser. */
export const liveFiguresPath = (org: string, look: { city: string; date: string }) =>
  withQuery(`${adminApi(org)}/live-figures`, new URLSearchParams({ ...look, tz: Intl.DateTimeFormat().resolvedOptions().timeZone }).toString());
export const saveProfile = (org: string, email: string, values: RecordValues, version: number | undefined, reason: string) =>
  request<PortalRecord>(`${memberPath(org, email)}/profile`, { method: 'PUT', body: { values, version, reason } });
export const saveMemberPlaces = (org: string, email: string, places: string[], reason: string) =>
  request<PortalRecord>(`${memberPath(org, email)}/places`, { method: 'PUT', body: { places, reason } });
export const saveMemberRoles = (org: string, email: string, roles: string[], reason: string) =>
  request<PortalRecord>(`${memberPath(org, email)}/roles`, { method: 'PUT', body: { roles, reason } });
export const askChange = (org: string, ask: AccessAsk) => request<PortalRecord>(`${adminApi(org)}/member-changes`, { method: 'POST', body: ask });
export const cancelChange = (org: string, id: string, reason: string) =>
  request<PortalRecord>(`${adminApi(org)}/member-changes/${encodeURIComponent(id)}/cancel`, { method: 'POST', body: { reason } });
export const askPortals = (org: string, portals: string[], reason: string) =>
  request<PortalRecord>(`${adminApi(org)}/access-requests`, { method: 'POST', body: { portals, reason } });

// ---- Settings ----

/** `warnings`: the brand's colours that are hard to read, in words. */
export type SettingsAnswer = { record: PortalRecord | null; warnings?: string[]; presets?: { date: string[]; time: string[] }; defaults?: { minSignupAge: number } };
export const brandingPath = (org: string) => `${adminApi(org)}/settings/branding`;
export const appSettingsPath = (org: string) => `${adminApi(org)}/settings/app`;
export const saveSettings = (path: string, values: RecordValues, version: number | null) =>
  request<SettingsAnswer>(path, { method: 'PUT', body: { values, version } });

// ---- Categories ----

export type CategoryLevel = 'super' | 'category' | 'sub';
export const createCategory = (org: string, values: RecordValues) =>
  request<PortalRecord>(`${adminApi(org)}/categories`, { method: 'POST', body: { values } });
export const updateCategory = (org: string, record: PortalRecord, values: RecordValues) =>
  request<PortalRecord>(`${adminApi(org)}/categories/${encodeURIComponent(record.id)}`, { method: 'PUT', body: { values, version: record.version } });
export const deleteCategory = (org: string, record: PortalRecord) =>
  request<{ deleted: number }>(withQuery(`${adminApi(org)}/categories/${encodeURIComponent(record.id)}`, `version=${record.version}`), { method: 'DELETE' });
/** Only an owner locks a category: nobody renames, hides or deletes it until it is unlocked. */
export const lockCategory = (org: string, record: PortalRecord, locked: boolean) =>
  request<PortalRecord>(`${adminApi(org)}/categories/${encodeURIComponent(record.id)}/lock`, { method: 'PUT', body: { locked, version: record.version } });

// ---- Service areas ----

export type Zone = { name: string; pins: string[] };
/** A list kept as JSON text; empty when it cannot be read. */
function listIn<T>(raw: unknown): T[] {
  try {
    const v: unknown = JSON.parse(str(raw));
    return Array.isArray(v) ? (v as T[]) : [];
  } catch {
    return [];
  }
}
/** The zones a location keeps. */
export const zonesOf = (raw: unknown) => listIn<Zone>(raw);
export type Served = { pin: string; served: boolean; places: Array<{ id: string; name: string; city: string | null; zone: string | null; status: string; launchDate: string | null; note: string | null }> };
export const saveZones = (org: string, location: PortalRecord, zones: Zone[]) =>
  request<PortalRecord>(`${adminApi(org)}/locations/${encodeURIComponent(location.id)}/zones`, { method: 'PUT', body: { zones, version: location.version } });
export const suggestZones = (org: string, place: { city: string; state: string; country: string }) =>
  request<{ zones: Zone[] }>(`${adminApi(org)}/suggest-zones`, { method: 'POST', body: place });
export const findPin = (org: string, pin: string) => request<Served>(withQuery(`${adminApi(org)}/service-area`, `pin=${encodeURIComponent(pin)}`));

/** A page of another portal: its address there. Nothing when the path leads out of that portal. */
export function pageIn(portal: string | undefined, path: unknown): string | null {
  if (!portal || !str(path).startsWith('/')) return null;
  const url = new URL(str(path), portal);
  return url.origin === new URL(portal).origin ? url.href : null;
}

// ---- Partners ----

/** Someone who works for a partner; `role` is what they do there. */
export type Contact = { name: string; email: string; phone: string; role: string };
export const contactsOf = (raw: unknown) => listIn<Contact>(raw);
export const savePartnerPeople = (org: string, partner: PortalRecord, people: Contact[]) =>
  request<PortalRecord>(`${adminApi(org)}/partners/${encodeURIComponent(partner.id)}/people`, { method: 'PUT', body: { people, version: partner.version } });

// ---- Membership ----

/** People who want to hear about a plan; `plan` null: those who named none (and the total). */
export type Interest = { plan: string | null; subscribed: number; members: number; unsubscribed: number };
/** A plan's line: its `id`, how many were `told` that it is open, how many of those were `notReached`, and how many are left to tell. */
export type PlanInterest = Interest & { id: string; told: number; notReached: number; toTell: number };
export const interestPath = (org: string) => `${adminApi(org)}/plan-interest`;
export const tellPlan = (org: string, body: { plan: string; subject: string; text: string }) =>
  request<{ sent: number; left: number }>(`${interestPath(org)}/tell`, { method: 'POST', body });

const awardsPath = (org: string) => `${adminApi(org)}/badge-awards`;
export type BadgeProgress = {
  badge: { id: string; title: string; description: string | null; image: FileValue | null; condition: string };
  held: boolean; revoked: boolean; award: { id: string; at: string; reason: string | null; given: string } | null; has: number | null; needs: number | null;
};
export const progressPath = (org: string, email: string) => withQuery(`${awardsPath(org)}/progress`, `email=${encodeURIComponent(email)}`);
export const giveBadge = (org: string, give: { badge: string; email: string; reason: string }) => request<PortalRecord>(awardsPath(org), { method: 'POST', body: give });
export const revokeBadge = (org: string, id: string, reason: string) => request<PortalRecord>(`${awardsPath(org)}/${encodeURIComponent(id)}/revoke`, { method: 'POST', body: { reason } });
export const checkBadges = (org: string) => request<{ given: number }>(`${awardsPath(org)}/check`, { method: 'POST' });

// ---- Email validations ----

export type Check = { key: string; passed: boolean | null };
export type Validation = { record: PortalRecord; checks: Check[] };
export type EmailStats = {
  from: string;
  to: string;
  total: number;
  /** Different addresses among the checks. */
  unique: number;
  verdicts: { valid: number; risky: number; invalid: number };
  /** The same number of days just before. */
  previous: { total: number; unique: number; verdicts: { valid: number; risky: number; invalid: number } };
  days: string[];
  trend: { valid: number[]; risky: number[]; invalid: number[] };
  portals: Array<{ portal: string; valid: number; risky: number; invalid: number; total: number }>;
  failing: Array<{ key: string; count: number }>;
};
export const emailPath = (org: string) => `${adminApi(org)}/email-validations`;
export const statsPath = (org: string, days: number) => `${emailPath(org)}/stats?days=${days}`;
/** A page of the log, and the portals that ever asked for a check. */
export type LogPage = Page & { portals: string[] };
export const logPath = (org: string, query: TableQuery) => withQuery(`${emailPath(org)}/log`, tableParams(query));
/** What the latest check of each address says; an address nobody checked is not in the answer. */
export const emailStatuses = (org: string, emails: string[]) =>
  request<{ statuses: Record<string, { status: string }> }>(withQuery(`${emailPath(org)}/statuses`, new URLSearchParams({ emails: emails.join(',') }).toString()));
export const checkEmail = (org: string, email: string) => request<Validation>(emailPath(org), { method: 'POST', body: { email } });
export const revalidate = (org: string, id: string) =>
  request<Validation>(`${emailPath(org)}/${encodeURIComponent(id)}/revalidate`, { method: 'POST' });

export const CHECK_LABELS: Record<string, string> = {
  syntax: 'Valid syntax',
  'mail-server': 'Domain accepts mail',
  'smtp-connection': 'Mail server answered',
  'mailbox-exists': 'Mailbox exists',
  'mailbox-enabled': 'Mailbox is active',
  'inbox-has-space': 'Inbox has space',
  'not-catch-all': 'Not a catch-all domain',
  'not-disposable': 'Not a throwaway address',
  'not-role-account': 'Not a role address',
};

// ---- What a person paid (told by Finance) ----

export type Payment = { id: string; reference: string; about: string; method: string; status: string; on: string; total: number; refunded: number };
type Sum = { count: number; total: number };
export type Payments = { email: string; currency: string; paid: Sum; refunded: Sum; kept: number; items: Payment[]; total: number };
export const paymentsPath = (org: string, email: string, query: TableQuery) => withQuery(`${memberPath(org, email)}/payments`, tableParams(query));

// ---- Sign-in codes, addresses and "My data" (each person's own, only they open them) ----

export type CodeChannel = 'email' | 'whatsapp' | 'sms';
export type CodeWay = { channel: CodeChannel; label: string; address: string; on: boolean; usable: boolean; canToggle: boolean; canVerify: boolean; note: string };
/** How the last "is this number yours" code went: `page` is where the code is typed. */
export type CodeCheck = { status: string; channel: string; page?: string; error?: string };
export type CodeWays = { email: string; channels: CodeWay[]; check: CodeCheck | null };
export const codeWaysPath = (org: string, email: string) => `${memberPath(org, email)}/code-channels`;
export const setCodeWay = (org: string, email: string, channel: CodeChannel, enabled: boolean) =>
  request<CodeWays>(codeWaysPath(org, email), { method: 'PUT', body: { channel, enabled } });
export const verifyCodeWay = (org: string, email: string, channel: CodeChannel) =>
  request<CodeWays>(`${codeWaysPath(org, email)}/verify`, { method: 'POST', body: { channel } });

export type MyAddress = {
  id: string; label: string; name: string; phone: string; line1: string; line2: string; landmark: string; city: string; state: string; postalCode: string; country: string;
  lat: number | null; lng: number | null; placeId: string; isDefault: boolean;
};
export type MyAddresses = { items: MyAddress[]; most: number };
/** What the form sends. */
export type AddressValues = Omit<MyAddress, 'id'>;
export const addressesPath = (org: string, email: string) => `${memberPath(org, email)}/addresses`;
export const saveAddress = (org: string, email: string, id: string | null, values: AddressValues) =>
  request<MyAddresses>(id ? `${addressesPath(org, email)}/${encodeURIComponent(id)}` : addressesPath(org, email), { method: id ? 'PUT' : 'POST', body: values });
export const removeAddress = (org: string, email: string, id: string) => request<MyAddresses>(`${addressesPath(org, email)}/${encodeURIComponent(id)}`, { method: 'DELETE' });
export const defaultAddress = (org: string, email: string, id: string) =>
  request<MyAddresses>(`${addressesPath(org, email)}/${encodeURIComponent(id)}/default`, { method: 'POST' });
export const exportPath = (org: string, email: string) => `${memberPath(org, email)}/export`;

export type PlaceHit = { placeId: string; name: string; line: string };
export type PlaceDetails = {
  placeId: string; lat: number; lng: number; line1: string; line2: string; landmark: string; city: string; state: string; postalCode: string; country: string;
};
/** The places a provider names for a few words, and the lines and pin of the one that was picked (asked of Integrations). */
export const searchPlaces = (org: string, q: string) => request<{ items: PlaceHit[] }>(`${adminApi(org)}/places/search`, { method: 'POST', body: { q } });
export const placeDetails = (org: string, placeId: string) => request<PlaceDetails>(`${adminApi(org)}/places/details`, { method: 'POST', body: { placeId } });
