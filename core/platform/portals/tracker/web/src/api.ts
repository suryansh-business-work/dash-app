/** The Time Tracker's API, as its pages use it (`../../server/src/routes.rs`). Times are milliseconds, days `YYYY-MM-DD`. */
import { orgApi, request, withQuery } from '@dashapp/platform-ui';

/** How long somebody was in each state they chose themselves, where the organization keeps it. Never work. */
export type Breaks = { lunch: number; break: number; meeting: number; away: number };
export type DayStatus = 'weekly' | 'holiday' | 'leave' | 'future' | 'done' | 'today' | 'none' | 'short';
export type Line = {
  day: string; status: DayStatus; targetMs: number; activeMs: number; offComputerMs: number; workedMs: number; idleMs: number;
  activity: number | null; name: string | null; breaks: Breaks;
};
export type Total = Omit<Line, 'day' | 'status' | 'name'> & { missingMs: number; overMs: number };

export type Grant = {
  email: string; name: string; active: boolean; manager: string; targetMinutes: number | null; days: string[] | null; timeZone: string; ownTimeZone: string;
  note: string; invitedAt: number | null; invitedBy: string; endedAt: number | null;
};
export type Presence = { state: string; note: string; since: number | null };
export type Fact = { key: string; text: string };
/** `text` is everything in plain words, for the app; `own` and `policy` are its two parts. */
export type ConsentText = {
  version: string; title: string; text: string; facts: Fact[]; own: string; policy: { id: string; title: string; revision: string; content: string } | null;
};
export type Given = { version: string; acceptedAt: number; withdrawnAt: number | null; device: string; name: string };
export type Look = { by: string; name: string; what: 'screenshot' | 'places'; of: number; at: number; times: number };
export type Notice = { id: string; title: string; text: string; from: string; at: number };
export type PastNotice = Notice & { seen: boolean };
export type SentNotice = Notice & { by: string; to: string[]; seen: string[] };
export type Device = {
  id: string; email: string; person?: string | null; name: string; platform: string; osName: string; osVersion: string; arch: string; appVersion: string;
  cpuModel: string; memoryMb: number | null; resolution: string; screens: number | null; timeZone: string; online: boolean; state: string;
  lastSeenAt: number; createdAt: number; clockOffsetMs: number; waiting: number;
};
export type Today = {
  day: string; targetMs: number; activeMs: number; idleMs: number; offComputerMs: number; present: boolean;
  dayOff: { kind: string; name: string } | null;
};
/** Who is signed in. The parts after `login` are only there for somebody with access. */
export type Me = {
  email: string; name: string; leads: boolean; manages: boolean; offComputer: boolean; login: string; access: Grant | null;
  presence?: Presence; consent?: ConsentText & { acceptedAt: number | null; nameRequired: boolean }; consents?: Given[]; looks?: Look[]; notices?: Notice[];
  unread?: number; devices?: Device[]; today?: Today;
};
/** Somebody who may track time: everything `Me` can have. */
export type Tracked = Required<Me> & { access: Grant };

export type Choice = { value: string; label: string };
export type Claim = {
  id: string; person: string; name?: string | null; day: string; from: string; minutes: number; reason: string; project: string | null; projectName: string | null; task: string | null; taskTitle: string | null;
  note: string; status: string; decidedBy: string; decisionNote: string; createdAt: string;
};
export type MyClaims = { claims: Claim[]; enabled: boolean; maxDaysBack: number; reasons: Choice[]; access: boolean };
export type Project = { id: string; name: string; code: string; client: string; color: string; tasks: Array<{ id: string; title: string; mine: boolean }> };
/** `defaultProject`: where time goes that nobody chose a project for. */
export type Choices = { projects: Project[]; defaultProject: string | null };

export type Days = { days: Line[]; total: Total; today: string; person: { email: string; name: string; timeZone: string } };
export type AppTime = { name: string; title?: string; ms: number };
export type Session = {
  id: string; startedAt: number; endedAt: number | null; endReason: string | null; project: string; task: string; note: string;
  activeMs: number; idleMs: number; keys: number; clicks: number;
};
export type Shot = {
  id: string; session: string; takenAt: number; screen: number; width: number; height: number; blurred: boolean; webcam: boolean; deletableUntil: number | null;
  /** How busy the piece was in which it was taken, 0 to 100, while it is known. */
  activity: number | null;
};
export type Interval = { startedAt: number; endedAt: number; activeMs: number; idleMs: number; keys: number; clicks: number; project: string; apps: AppTime[] };
export type Place = { id: string; day: string; at: number; latitude: number; longitude: number; accuracy: number; kind: string };
/** The attendance somebody marked themselves. */
export type Mark = { at: number; status: string; label: string; note: string };
export type Day = {
  day: Line; sessions: Session[]; apps: AppTime[]; screenshots: Shot[]; intervals: Interval[]; places: Place[]; claims: Claim[]; attendance: Mark | null;
  person: { email: string; name: string; timeZone: string }; detailsGone: boolean; mayDelete: boolean;
};

export type LivePerson = {
  email: string; name: string; online: boolean; state: string; presence: Presence; lastSeenAt: number | null; appVersion: string | null; connected: boolean;
  session: { startedAt: number; project: string; task: string; note: string } | null; today: Line | null; timeZone: string;
};
export type Live = { at: number; people: LivePerson[] };

export type Message = { id: string; at: number; from: 'me' | 'manager' | 'person'; name: string; text: string };
export type Conversation = { messages: Message[]; person: { email: string; name: string } };
export type Thread = { email: string; name: string; last: Message | null; unread: number };

export type Part = { id: string; name: string; ms: number };
export type Report = {
  from: string; to: string; people: Array<{ email: string; name: string; days: Line[]; total: Total }>; days: Line[]; total: Total; projects: Part[]; apps: Part[];
};

/** `rate`: what a client pays for an hour. `pay` (only in the list of rates): what an hour earns the person. */
export type Share = { email: string; name: string; ms: number; rate: number | null; amount: number; pay?: number | null };
export type BilledProject = {
  id: string; name: string; client: string; people: Share[]; ms: number; billable: boolean; unpriced: boolean; rate: number | null; amount: number;
  budgetHours: number | null; budgetAmount: number | null; usedMs: number; usedAmount: number;
};
export type Bill = { currency: string; projects: BilledProject[]; ms: number; billableMs: number; amount: number; rates: Share[] };

export type Earnings = { earnings: { currency: string; rate: number; ms: number; amount: number } | null };
export type ProjectTime = {
  project: { id: string; name: string; client: string };
  sessions: Array<{ id: string; email: string; name: string; day: string; startedAt: number; endedAt: number | null; task: string; note: string; activeMs: number }>;
  away: Array<{ email: string; name: string; ms: number }>;
};

export type Work = { days: string[]; targetMinutes: number };
export type RosterPerson = Grant & { consentAt: number | null; consentName: string; devices: number; lastSeenAt: number | null };
export type Roster = { people: RosterPerson[]; mayEdit: boolean; work: Work };

export type Settings = {
  intervalMinutes: number; syncMinutes: number;
  screenshots: { perInterval: number; random: boolean; blur: boolean; maxWidth: number; quality: number; sound: boolean; inApp: boolean };
  windowTitles: boolean;
  webcam: { enabled: boolean; corner: string };
  idle: { afterSeconds: number; pauseMinutes: number };
  schedule: { enabled: boolean; days: string[]; start: string; stop: string };
  location: { enabled: boolean; everyMinutes: number; minMeters: number };
  offComputer: { enabled: boolean; maxDaysBack: number };
  deleteScreenshots: { allowed: boolean; withinMinutes: number };
  keep: { screenshotDays: number; activityDays: number };
  work: Work & { recordDaysOff: boolean };
  attendance: boolean;
  askAttendance: boolean;
  digest: { daily: boolean; weekly: boolean; hour: number; to: string[] };
  ownReport: { daily: boolean; weekly: boolean; monthly: boolean; hour: number };
  billing: { currency: string };
  loginLink: string;
  consentText: string;
  consentName: boolean;
  consentPolicy: string;
  breaks: boolean;
  defaultProject: string;
};
export type Named = { id: string; name: string };
export type SavedSettings = { settings: Settings; version: number; consent: ConsentText; mayEdit: boolean; currency: string; policies: Named[]; projects: Named[] };

export type Setup = {
  steps: Array<{ id: 'settings' | 'consent' | 'people' | 'app'; done: boolean }>; hidden: boolean; consent: ConsentText; login: string; releases: number;
};

export type Platform = 'win32' | 'darwin' | 'linux' | 'android' | 'ios';
export type ReleaseFile = { platform: Platform; arch: string; name: string; url: string; size: number; sha256: string };
export type Release = {
  id: string; version: string; minimumVersion: string; notes: string; published: boolean; publishedAt?: number | null; files: ReleaseFile[]; at?: number; by?: string;
  /** The installers were found on the server; nobody wrote this release. */
  auto?: boolean;
};

export type Link = {
  code: string; expiresAt: number; email: string; orgs: Array<{ slug: string; name: string; logo: string | null; access: boolean }>;
  device: { name: string; platform: string; osName: string; appVersion: string };
};

/** A path of the organization's API with the filled parts of `query`. */
export function api(org: string, path: string, query: Record<string, string> = {}): string {
  return withQuery(`${orgApi(org)}/${path}`, new URLSearchParams(Object.entries(query).filter(([, v]) => v !== '')).toString());
}

const id = encodeURIComponent;
const send = <T>(method: 'POST' | 'PUT' | 'DELETE', path: string, body?: unknown) => request<T>(path, { method, body });

export const answerConsent = (org: string, version: string, accept: boolean, name = '') => send<Me>('POST', api(org, 'me/consent'), { version, accept, name });
export const setPresence = (org: string, state: string, note: string) => send('PUT', api(org, 'me/presence'), { state, note });
export const setTimeZone = (org: string, timeZone: string) => send<{ timeZone: string }>('PUT', api(org, 'me/time-zone'), { timeZone });
export const noticeSeen = (org: string, notice: string) => send('POST', api(org, `me/notices/${id(notice)}/seen`), {});

export type NewClaim = { id: string; day: string; from: string; minutes: number; reason: string; project: string | null; task: string | null; note: string };
export const makeClaim = (org: string, claim: NewClaim) => send('POST', api(org, 'me/claims'), claim);
export const withdrawClaim = (org: string, claim: string) => send('POST', api(org, `me/claims/${id(claim)}/withdraw`), {});
export const decideClaim = (org: string, claim: string, approve: boolean, note: string) => send('POST', api(org, `team/claims/${id(claim)}/decision`), { approve, note });

export const shotPath = (org: string, shot: string, person: string) => api(org, `screenshots/${id(shot)}`, { person });
export const thumbPath = (org: string, shot: string, person: string) => api(org, `screenshots/${id(shot)}`, { person, size: 'thumb' });
export const deleteShot = (org: string, shot: string, person: string) => send('DELETE', shotPath(org, shot, person));

/** The conversation of one person with the people who manage their time: my own without `person`. */
export const threadPath = (org: string, person = '') => api(org, person ? `team/messages/${id(person)}` : 'me/messages');
export const writeMessage = (org: string, person: string, text: string) => send('POST', threadPath(org, person), { text });
export const sendNotice = (org: string, notice: { title: string; text: string; to: string[] }) => send('POST', api(org, 'team/notices'), notice);
export const takeNoticeBack = (org: string, notice: string) => send('DELETE', api(org, `team/notices/${id(notice)}`));

export type PersonInput = { email: string; manager: string; targetMinutes: number | null; days: string[] | null; note: string };
export const givePerson = (org: string, person: PersonInput) => send('POST', api(org, 'people'), person);
export const changePerson = (org: string, person: PersonInput) => send('PUT', api(org, `people/${id(person.email)}`), person);
export const endPerson = (org: string, email: string) => send('DELETE', api(org, `people/${id(email)}`));
export const removeDevice = (org: string, device: string) => send('DELETE', api(org, `devices/${id(device)}`));

export type RateInput = { kind: 'person' | 'project' | 'pay'; id: string; rate: number | null; billable: boolean; budgetHours: number | null; budgetAmount: number | null };
export const saveRate = (org: string, rate: RateInput) => send('PUT', api(org, 'billing/rates'), rate);
export const askInvoice = (org: string, invoice: { project: string; from: string; to: string }) => send('POST', api(org, 'billing/invoices'), invoice);

export const saveSettings = (org: string, settings: Settings, version: number) => send<SavedSettings>('PUT', api(org, 'settings'), { settings, version });
export const previewSettings = (org: string, settings: Settings, version: number) => send<SavedSettings>('POST', api(org, 'settings/preview'), { settings, version });
export const setupStep = (org: string, step: { consent?: string; hidden?: boolean }) => send<Setup>('POST', api(org, 'setup'), step);

export type ReleaseInput = Pick<Release, 'version' | 'minimumVersion' | 'notes' | 'published' | 'files'>;
export const saveRelease = (release: string | null, input: ReleaseInput) => (release ? send('PUT', `/api/releases/${id(release)}`, input) : send('POST', '/api/releases', input));
export const deleteRelease = (release: string) => send('DELETE', `/api/releases/${id(release)}`);

export const linkPath = (code: string) => `/api/device-links/${id(code)}`;
export const answerLink = (code: string, org: string | null) => (org ? send('POST', `${linkPath(code)}/approve`, { org }) : send('POST', `${linkPath(code)}/deny`, {}));
