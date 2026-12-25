// The shapes of the device API, version 1 (core/platform/portals/tracker/DEVICE_API.md). Times are milliseconds since
// 1970, days are `YYYY-MM-DD` in the person's time zone, durations end in `Ms`.

export const API_VERSION = '1';

export type Platform = 'win32' | 'darwin' | 'linux';

export type DeviceFacts = {
  name: string; platform: Platform; appVersion: string; machineId: string; osName: string; osVersion: string; arch: string;
  cpuModel?: string; cpuCores?: number; memoryMb?: number; locale?: string; timeZone?: string; screens?: number; resolution?: string;
};

/** The look of an organization's login page, or of the standard one. */
export type LoginPage = {
  name?: string; heading?: string; text?: string;
  imageUrl: string | null; imageDarkUrl: string | null; imageAlt: string; imageSide: string;
  panelTitle: string; panelText: string;
  brandColor?: string | null; logoUrl?: string | null; support?: string;
};

export type Pairing = { pairId: string; userCode: string; verifyUrl: string; portalUrl: string; expiresAt: number; expiresInSeconds: number; pollSeconds: number };

export type Person = { email: string; name: string; timeZone: string };
/** `login` is the link of the organization's own login page; empty when it has none. */
export type Org = { slug: string; name: string; login?: string };

export type TokenAnswer =
  | { status: 'pending'; pollSeconds: number }
  | { status: 'connected'; token: string; device: { id: string; name: string }; person: Person; org: Org; portalUrl: string };

export type Weekday = 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat' | 'sun';
export type Corner = 'top-left' | 'top-right' | 'bottom-left' | 'bottom-right';

export type Settings = {
  version: number;
  intervalMinutes: number;
  syncMinutes: number;
  screenshots: { perInterval: number; random: boolean; blur: boolean; maxWidth: number; quality: number; sound: boolean; /** People may look at their own pictures in the app. */ inApp: boolean };
  windowTitles: boolean;
  webcam: { enabled: boolean; corner: Corner };
  idle: { afterSeconds: number; pauseMinutes: number };
  schedule: { enabled: boolean; days: Weekday[]; start: string; stop: string };
  location: { enabled: boolean; everyMinutes: number; minMeters: number };
  offComputer: { enabled: boolean; maxDaysBack: number; reasons: { value: string; label: string }[] };
  deleteScreenshots: { allowed: boolean; withinMinutes: number };
  /** A yes to the text needs the person's full name. The same as `nameRequired` of the text, and never out of date. */
  consentName: boolean;
  /** People mark their attendance before they record. */
  askAttendance: boolean;
};

export type Today = {
  day: string; endsAt: number; targetMs: number; activeMs: number; idleMs: number; offComputerMs: number; present: boolean;
  dayOff: { kind: 'weekly' | 'holiday' | 'leave'; name: string } | null;
};

export const PRESENCES = ['working', 'lunch', 'break', 'meeting', 'away'] as const;
export type PresenceState = (typeof PRESENCES)[number];
export type Presence = { state: PresenceState; note: string; since: number };

export type Notice = { id: string; title: string; text: string; from: string; at: number };
/** A notice in the list of all, also after it was seen. */
export type PastNotice = Notice & { seen: boolean };
export type ServerSession = { id: string; endedAt: number | null; endReason: string | null };

export type Heartbeat = {
  clientNow: number;
  state: 'recording' | 'paused' | 'idle' | 'stopped';
  sessionId?: string;
  waiting: { intervals: number; screenshots: number };
  device?: DeviceFacts;
};

export type HeartbeatAnswer = {
  serverNow: number;
  clockOffsetMs: number;
  person: Person;
  org: Org;
  mayRecord: { ok: boolean; code: string | null; message: string | null };
  consent: { version: string; accepted: boolean; acceptedAt: number | null };
  settings: Settings;
  today: Today;
  presence: Presence;
  session: ServerSession | null;
  projectsVersion: string;
  notices: Notice[];
  unreadMessages: number;
  update: { available: boolean; required: boolean; version: string | null };
};

export type ConsentText = { version: string; title: string; text: string; facts: { key: string; text: string }[]; accepted: boolean; acceptedAt: number | null };
export type ConsentReply = 'accept' | 'decline' | 'withdraw';

export type EndReason = 'stopped' | 'switched' | 'idle' | 'schedule' | 'quit' | 'sleep' | 'other';
export type Session = { id: string; startedAt: number; endedAt: number | null; endReason: EndReason | null; project: string | null; task: string | null; note: string };
export type AppTime = { name: string; title?: string; ms: number };
export type Interval = { id: string; session: string; startedAt: number; endedAt: number; activeMs: number; idleMs: number; keys: number; clicks: number; apps: AppTime[] };

export type ItemResult = { id: string; status: 'stored' | 'duplicate' | 'refused'; code?: string; message?: string };
export type SyncAnswer = { clockOffsetMs: number; sessions: ItemResult[]; intervals: ItemResult[]; today: Today };

export type ShotFacts = { id: string; session: string; takenAt: number; screen: number; width: number; height: number; size: number; sha256: string; blurred: boolean; webcam: boolean; /** The same picture, small, in base64. */ thumb?: string };
export type ShotAnswer = { id: string; partBytes: number; missing: number[]; done: boolean };

export type Place = { id: string; at: number; latitude: number; longitude: number; accuracy: number };
/** A place the server keeps: from recording, or from the mark of the attendance. */
export type KeptPlace = Place & { day: string; kind: 'track' | 'attendance' };

export type Mark = { at: number; status: string; label: string; note: string };
export type Attendance = {
  asked: boolean; day: string;
  /** Also when the first session of the day made the attendance; then there is no `mark`. */
  marked: boolean;
  mark: Mark | null;
  statuses: { value: string; label: string }[];
  /** The place may be added. */
  place: boolean;
};
export type NewMark = { status: string; note: string; place?: Pick<Place, 'latitude' | 'longitude' | 'accuracy'> };

export type Project = { id: string; name: string; code: string; client: string; color: string; tasks: Task[] };
/** `mine`: it is this person's own. Those come first, and so do the projects that have one. */
export type Task = { id: string; title: string; mine: boolean };
/** Time without a project counts for `defaultProject`, when there is one. */
export type Projects = { version: string; projects: Project[]; defaultProject: string | null };

export type DayStatus = 'done' | 'short' | 'today' | 'leave' | 'holiday' | 'weekly' | 'none' | 'future';
export type Day = {
  day: string; status: DayStatus; targetMs: number; activeMs: number; offComputerMs: number; workedMs: number; idleMs: number;
  activity: number | null; name: string | null;
};
export type Days = {
  days: Day[];
  total: { targetMs: number; activeMs: number; offComputerMs: number; workedMs: number; idleMs: number; missingMs: number; overMs: number; activity: number | null };
};
export type DayShot = { id: string; takenAt: number; screen: number; blurred: boolean; webcam: boolean; /** Percent of the piece of time it belongs to; null when that did not arrive. */ activity: number | null; deletableUntil: number };
export type DayDetail = {
  day: Day;
  sessions: { id: string; startedAt: number; endedAt: number | null; project: string | null; task: string | null; note: string; activeMs: number; idleMs: number; keys: number; clicks: number }[];
  apps: { name: string; ms: number }[];
  screenshots: DayShot[];
  attendance: Mark | null;
};

/** What the worked hours are worth. The server does the sum; `rate` is null when the organization does not use this. */
export type Earnings = { currency: string; rate: number | null; today: { workedMs: number; amount: number }; month: { workedMs: number; amount: number } };

export type ClaimStatus = 'pending' | 'approved' | 'rejected' | 'withdrawn';
export type Claim = {
  id: string; day: string; from: string; minutes: number; reason: string; project: string | null; projectName: string | null; task: string | null; taskTitle: string | null; note: string;
  status: ClaimStatus; decidedBy: string | null; decisionNote: string | null;
};
export type NewClaim = Pick<Claim, 'id' | 'day' | 'from' | 'minutes' | 'reason' | 'project' | 'task' | 'note'>;

export type Message = { id: string; at: number; from: 'me' | 'manager'; name: string; text: string };
export type Messages = { messages: Message[]; unread: number };

export type UpdateAnswer = {
  available: boolean; required: boolean; version: string | null; minimumVersion: string | null; notes: string | null; publishedAt: number | null;
  file: { name: string; url: string; size: number; sha256: string; arch: string } | null;
  downloadsUrl: string;
};
