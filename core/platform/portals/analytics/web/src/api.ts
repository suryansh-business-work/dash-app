import { orgApi } from '@dashapp/platform-ui';

/** How a figure is written: the server's tile formats. Percentages are 0–100, durations milliseconds. */
export type FigureFormat = 'number' | 'currency' | 'percent' | 'duration' | 'seconds' | 'days';

/** What a period is compared with: the one before it, or the same days a year earlier. */
export type Compare = 'previous' | 'year';

export type Window = { from: string; to: string; days: number; granularity: 'day' | 'week' | 'month'; buckets: string[]; offset: number; compare: Compare };

/** What a figure should reach: the goal as it was set, the line for this period, and whether it was met (null: not measured). */
export type Target = { goal: number; line: number; met: boolean | null };

export type Tile = {
  key: string;
  label: string;
  value: number | null;
  previous: number | null;
  format: FigureFormat;
  higherIsBetter: boolean;
  hint: string;
  /** A total: its target is set for a month and scaled to the period. */
  monthly?: boolean;
  target?: Target;
};

export type Line = { key: string; label: string; values: number[] };
export type Trend = { key: string; title: string; format: FigureFormat; buckets: string[]; series: Line[] };
export type Slice = { key: string; label: string; value: number };
export type Breakdown = { key: string; title: string; format: FigureFormat; slices: Slice[] };
export type Table = { title: string; columns: Array<[string, FigureFormat]>; rows: Array<[string, Array<number | null>]> };
export type Board = { tiles: Tile[]; trends: Trend[]; breakdowns: Breakdown[]; table: Table | null };
/** The dashboards of the platform itself, for its team only. */
export type TechnicalArea = 'server' | 'database' | 'answers' | 'background' | 'keys' | 'stress';

/** The dashboards made of what other portals told about single records. */
export type DepartmentArea = 'payments' | 'payouts' | 'support' | 'people' | 'staff' | 'legal' | 'forms' | 'links' | 'money' | 'customers' | 'messages' | 'campaigns' | 'content' | 'manual'
  | 'automated' | 'social' | 'errors' | 'safety' | 'files';

/** `since`: when Analytics first heard of the records behind a department's dashboard. */
export type BoardAnswer = { window: Window; board: Board; since?: string | null };

/** A file of downloads as it was read: what it holds, the days that have numbers already, and its wrong lines. */
export type InstallsImport = {
  days: number;
  first: string | null;
  last: string | null;
  platforms: string[];
  installs: number;
  replaced: number;
  problems: Array<{ line: number; problem: string }>;
  wrong: number;
};

/** One time numbers of the app stores came in, by key, by file or by the assistant. */
export type InstallLogLine = { at: string; via: 'key' | 'file' | 'assistant'; by: string; ok: boolean; source: string; sourceId: string; days: number | null; first: string | null; last: string | null; installs: number | null; problem: string };
export type InstallLog = { total: number; page: number; pageSize: number; items: InstallLogLine[] };

export type JobRun = { id: string; startedAt: string; tookMs: number | null; outcome: 'done' | 'failed' | 'running' | 'stopped'; detail: string; by: string };
export type Job = { key: string; title: string; about: string; everySeconds: number; running: boolean; nextAt: string | null; last: JobRun | null; runs: number; failed: number };

type StorageLimit = { bytes: number; percent: number; step: 0 | 80 | 100; reason: string; by: string; at: string };
export type StorageAnswer = {
  countedAt: string | null;
  bytes: number;
  kinds: Array<{ key: string; label: string; count: number; bytes: number }>;
  /** Null before a week was counted. */
  growthPerDay: number | null;
  limit: StorageLimit | null;
  fullInDays: number | null;
  days: Array<{ day: string; bytes: number }>;
};
export type OrgStorage = { org: string; name: string; countedAt: string | null; bytes: number; limit: StorageLimit | null };

export type DataPart = { from: string; to: string; source: string; events: boolean; visits: boolean };
export type CountedPart = { until: string; events: number; visits: number; first: string | null; last: string | null };

/** Who opens a ready dashboard. `portals`: whose people usually do, besides owners and admins. */
export type BoardReaders = { area: string; label: string; who: 'usual' | 'managers' | 'people' | 'team'; emails: string[]; portals: string[] };
export type ReadersAnswer = { boards: BoardReaders[]; members: string[] };

export type Count = { key: string; count: number };
export type CountSeries = { buckets: string[]; counts: number[]; people: number[] };

export type Figures = {
  events: number;
  sessions: number;
  activeUsers: number;
  signedInUsers: number;
  screenViews: number;
  clicks: number;
  avgSessionMs: number | null;
  bounceRate: number | null;
  eventsPerSession: number | null;
  errors: number;
};

export type ProductAnswer = {
  window: Window;
  overview: {
    now: Figures;
    before: Figures;
    series: CountSeries;
    sessionsSeries: number[];
    topEvents: Count[];
    topScreens: Count[];
    platforms: Count[];
    versions: Count[];
    devices: Count[];
    systems: Count[];
    firstScreens: Count[];
  };
  tiles: Tile[];
  habits: Tile[];
  newUsers: number;
  returningUsers: number;
  truncated: boolean;
};

export type EventRow = { name: string; count: number; people: number; lastAt: string; adoption: number | null };
export type EventItem = {
  name: string;
  at: string;
  actor: string;
  userId: string | null;
  deviceId: string;
  sessionId: string;
  platform: string;
  appVersion: string;
  screenName: string;
  previousScreen: string;
  elementId: string;
  elementName: string;
  elementType: string;
  durationMs: number | null;
};
export type EventsAnswer = { window: Window; people: number; events: EventRow[]; series: CountSeries | null; truncated: boolean };

/** One event of the explorer, with where in the page it happened. */
export type ListedEvent = EventItem & Record<'id' | 'path' | 'title' | 'elementText' | 'targetHref' | 'osVersion' | 'deviceType' | 'sourceId', string>;
export type EventListAnswer = { window: Window; total: number; more: boolean; events: ListedEvent[] };
export type EventDetailAnswer = ListedEvent & { receivedAt: string; sourceName: string | null; properties: Record<string, unknown> };

/** Where a visit came from and what it was made with; "" is not known. */
export type Origin = Record<'channel' | 'source' | 'medium' | 'campaign' | 'term' | 'content' | 'referrer' | 'landing' | 'browser' | 'os' | 'country' | 'language', string>;

export type SessionItem = {
  sessionId: string;
  userId: string | null;
  deviceId: string;
  actor: string;
  platform: string;
  appVersion: string;
  osVersion: string;
  deviceType: string;
  startedAt: string;
  endedAt: string;
  timeMs: number;
  events: number;
  screenViews: number;
  clicks: number;
  errors: number;
  frustrations: number;
  entryScreen: string;
  exitScreen: string;
} & Origin;
export type SessionsAnswer = { window: Window; total: number; sessions: SessionItem[] };
export type SessionAnswer = { session: SessionItem; events: EventItem[] };

export type ScreenRow = {
  screenName: string;
  views: number;
  uniqueUsers: number;
  avgTimeMs: number | null;
  totalTimeMs: number;
  entries: number;
  exits: number;
  exitRate: number;
  bounceRate: number;
  /** 0 to 100 from bounces, exits, errors and frustration; null under 20 views. */
  score: number | null;
};
export type ScreenDetail = {
  screenName: string;
  views: number;
  avgTimeMs: number | null;
  series: CountSeries;
  previousScreens: Count[];
  nextScreens: Count[];
  elements: Count[];
  platforms: Count[];
};
export type ScreensAnswer = { window: Window; screens: ScreenRow[]; detail: ScreenDetail | null; truncated: boolean };

export type ElementRow = {
  key: string;
  elementId: string;
  elementName: string;
  elementType: string;
  screenName: string;
  clicks: number;
  uniqueUsers: number;
  repeatClicks: number;
  screenViews: number;
  ctr: number | null;
};
export type ElementDetail = {
  key: string;
  screenName: string;
  clicks: number;
  uniqueUsers: number;
  series: CountSeries;
  people: Count[];
  screens: Count[];
  platforms: Count[];
  versions: Count[];
};
export type ElementsAnswer = { window: Window; elements: ElementRow[]; series: CountSeries; detail: ElementDetail | null; truncated: boolean };

export type FunnelStep = { kind: string; value: string };
export type FunnelResult = {
  entered: number;
  conversionFromPrevious: number | null;
  conversionFromStart: number | null;
  dropped: number;
  medianMsFromPrevious: number | null;
};
/** `afterStopping`: per step, the screens its leavers opened next; "" is nowhere. */
export type FunnelAnswer = { window: Window; steps: FunnelStep[]; result: FunnelResult[]; afterStopping: Count[][]; truncated: boolean };
export type StepChoice = { step: string; label: string; count: number };
export type FunnelSteps = { events: StepChoice[]; screens: StepChoice[]; elements: StepChoice[]; ready: Array<{ name: string; steps: string[] }> };

export type Journey = { screens: string[]; ended: boolean; sessions: number; people: number; share: number | null };
export type JourneysAnswer = { window: Window; length: number; start: string | null; sessions: number; journeys: Journey[]; screens: Count[]; truncated: boolean };

export type CohortRow = { cohort: string; size: number; retained: Array<number | null> };
export type RetentionAnswer = { window: Window; retention: { offsets: number[]; rows: CohortRow[]; average: Array<number | null> }; truncated: boolean };

export type TimeShare = { key: string; timeMs: number };
export type TimeSpentUser = {
  actor: string;
  totalTimeMs: number;
  activeDays: number;
  sessions: number;
  avgDailyMs: number | null;
  avgMonthlyMs: number | null;
  avgSessionMs: number | null;
  lastSeenAt: number;
};
export type TimeSpentAnswer = {
  window: Window;
  timeSpent: {
    totalTimeMs: number;
    sessions: number;
    activeUsers: number;
    activeUserDays: number;
    avgPerUserMs: number | null;
    avgDailyPerUserMs: number | null;
    avgMonthlyPerUserMs: number | null;
    avgSessionMs: number | null;
    avgDaysActive: number | null;
    buckets: string[];
    totalSeries: number[];
    avgDailySeries: number[];
    dailyBands: Count[];
    platforms: TimeShare[];
    users: TimeSpentUser[];
  };
};

/** What apps told about a person, when the organization keeps it. */
export type KnownPerson = { name: string; email: string; phone: string };
export type UserRow = {
  actor: string;
  signedIn: boolean;
  events: number;
  sessions: number;
  firstSeenAt: string;
  lastSeenAt: string;
  lastPlatform: string;
  known?: KnownPerson | null;
};
export type UsersAnswer = { window: Window; total: number; users: UserRow[]; truncated: boolean };
export type AppTime = {
  todayMs: number;
  thisMonthMs: number;
  lifetimeMs: number;
  lifetimeSessions: number;
  lifetimeActiveDays: number;
  avgPerActiveDayMs: number | null;
  avgSessionMs: number | null;
  firstDay: string | null;
  daily: Array<{ date: string; timeMs: number; sessions: number }>;
  monthly: Array<{ month: string; timeMs: number; sessions: number; activeDays: number }>;
  platforms: TimeShare[];
};
/** What a person's visits said about them; null for someone seen only in single events. */
export type Facts = {
  firstSeen: string;
  lastSeen: string;
  sessions: number;
  events: number;
  clicks: number;
  errors: number;
  frustrations: number;
  devices: number;
  platforms: Count[];
  systems: Count[];
  versions: Count[];
  countries: Count[];
  languages: Count[];
  firstChannel: string;
  firstSource: string;
};
/** How much is kept about a person, before deleting it. */
export type PersonData = { person: string; events: number; sessions: number; devices: number; /** Their name, email or phone number is kept too. */ named?: boolean };
export type ProfileAnswer = { actor: string; signedIn: boolean; facts: Facts | null; appTime: AppTime; sessions: SessionItem[]; events: EventItem[]; known?: KnownPerson | null };

export type IngestKey = {
  id: string;
  sourceId: string;
  prefix: string;
  createdBy: string;
  createdAt: string | null;
  lastUsedAt: string | null;
  revokedAt: string | null;
  key?: string;
};

export type Dimension = keyof Origin | 'device';
export type Group = {
  key: string;
  visitors: number;
  sessions: number;
  share: number;
  bounceRate: number | null;
  avgTimeMs: number | null;
  goals: number;
  goalRate: number | null;
  value: number;
};
export type TrafficAnswer = {
  window: Window;
  tiles: Tile[];
  series: CountSeries;
  groups: Record<Dimension, Group[]>;
  goalEvents: string[];
  truncated: boolean;
};

export type LiveAnswer = {
  at: string;
  activeNow: number;
  signedIn: number;
  sessions: number;
  perMinute: number[];
  screens: Count[];
  channels: Count[];
  countries: Count[];
  devices: Count[];
  feed: EventItem[];
  truncated: boolean;
};

export type TrackingSettings = {
  collecting: boolean;
  samplePercent: number;
  excludedEvents: string[];
  excludedPaths: string[];
  goalEvents: string[];
  utcOffsetMinutes: number | null;
  retentionDays: number | null;
  /** Null: as long as events. 0: for good. */
  visitRetentionDays: number | null;
  /** Plain members may look at single people; off, only with a grant. */
  membersSeePeople: boolean;
  /** Who opens one person's page says why; the audit log keeps it. */
  reasonToOpenPeople: boolean;
  /** Keeps the name, email and phone number apps send, to find people by them. */
  keepNames: boolean;
};

/** Where one screen is clicked and how far it is seen. Rows and columns count from 0, at the top left. */
export type Heat = {
  clicks: number;
  cells: Array<{ row: number; column: number; clicks: number; share: number; element: string }>;
  /** Visits whose scrolling is known. */
  visits: number;
  averageDepth: number | null;
  reach: Array<{ depth: number; visits: number; share: number }>;
};
export type HeatmapAnswer = {
  window: Window;
  screens: string[];
  screen: string;
  /** The picture kept for the screen (Screen pictures), or null. */
  picture: { id: string; url: string; platform: string; record: string } | null;
  columns: number;
  rows: number;
  heat: Heat;
  compared: Heat | null;
  difference: Array<{ row: number; column: number; points: number }> | null;
};

/** One named part of a screen: how many visits saw it, used it, and for how long. */
export type ScreenPart = {
  name: string;
  views: number;
  clicks: number;
  clickRate: number | null;
  seenShare: number | null;
  averageExposureMs: number | null;
  /** Where it lies on the page, in percent from the top left; null when the page did not tell. */
  box: { x: number; y: number; w: number; h: number } | null;
  ignored: boolean;
};
export type ComponentsAnswer = {
  window: Window;
  screens: string[];
  screen: string;
  picture: HeatmapAnswer['picture'];
  pageViews: number;
  /** How tall the page is against how wide. */
  pageRatio: number | null;
  minViews: number;
  parts: ScreenPart[];
};

export type TrackingRule = {
  id: string;
  scope: 'everyone' | 'platform' | 'version' | 'person' | 'screen' | 'page' | 'event' | 'element';
  match: string;
  platform: string;
  action: 'leave-out' | 'sample' | 'track';
  percent: number | null;
  enabled: boolean;
  startsAt: string | null;
  endsAt: string | null;
  reason: string;
  updatedBy: string;
  updatedAt: string;
  state: 'active' | 'waiting' | 'ended' | 'off';
};
export type RulesAnswer = { rules: TrackingRule[] };
export type TrackingVerdict = { tracked: boolean; percent: number; because: string[] };

/** One change of the tracking settings and rules. `action` is settings, rules, imported, reset, started or "restored 3". */
export type PlanVersion = { version: number; at: string; by: string; action: string; reason: string; changes: string[]; settings: TrackingSettings; rules: string[] };
export type VersionsAnswer = { current: number; versions: PlanVersion[] };
export type ImportPreview = { changes: string[]; deletesOlder: boolean };

/** Access to tracking data beyond the reports, for a while. */
export type DataGrant = { id: string; email: string; rights: string[]; reason: string; by: string; at: string; endsAt: string; endedAt: string | null; endedBy: string | null; holds: boolean };
export type GrantsAnswer = { grants: DataGrant[]; members: string[] };

/** An estimate about one person: chances in percent, and what they are made of. */
export type Estimate = { actor: string; leaving: number; goal: number; reasons: string[]; lastSeenAt: string };
export type LookBack = { picked: number; cameTrue: number; cameTrueRate: number | null; others: number; othersRate: number | null };
export type PredictionsAnswer = {
  enough: boolean;
  people: number;
  needed: number;
  goals: string[];
  truncated: boolean;
  looksAtDays: number;
  aheadDays: number;
  likelyFrom: number;
  leaving?: number;
  reaching?: number;
  lookBack?: { leaving: LookBack; reaching: LookBack };
  mayLeave?: Estimate[];
  mayReach?: Estimate[];
};

export type AlertState = {
  checkedAt: string | null;
  notifiedAt: string | null;
  status: 'ok' | 'triggered' | 'error' | null;
  value: number | null;
  change: number | null;
  error: string | null;
};
export type CheckAnswer = { status: AlertState['status']; value: number | null; change: number | null; error: string | null; notified: boolean };

/** The last and next mail of a subscriber or a report. */
export type MailRun = { status: 'queued' | 'sent' | 'skipped' | 'failed' | null; error: string | null; lastSentAt: string | null; nextAt: string | null };

export type ReportPage = { area: string; label: string; board: Board };
export type ReportAnswer = { id: string; name: string; description: string; madeAt: string; window: Window; pages: ReportPage[]; /** Dashboards in it that the viewer may not open. */ closed?: string[] };

type Tally = { accepted: number; duplicates: number; left: Record<string, number>; refused: Record<string, number> };
export type SourceHealth = Tally & {
  id: string;
  name: string;
  kind: string;
  state: 'ok' | 'quiet' | 'waiting' | 'paused';
  lastAt: string | null;
  versions: Array<{ version: string; sessions: number; events: number; errors: number; lastAt: string }>;
};
export type HealthAnswer = {
  window: Window;
  collecting: boolean;
  total: Tally;
  /** False before the first batch was counted: the figures are unknown then, not zero. */
  measured: boolean;
  days: string[];
  accepted: number[];
  left: number[];
  refused: number[];
  sources: SourceHealth[];
};
export type EventName = { name: string; description: string; firstAt: string; lastAt: string; count: number; goal: boolean; excluded: boolean };

export type Schedule = { enabled: boolean; time: string; weekday: number; offset: number };

/** `/api/o/<org>/analytics/<path>`. */
export const analyticsApi = (org: string, path: string) => `${orgApi(org)}/analytics/${path}`;

// ---- Figures people choose themselves, and the dashboards they make of them ----

/** Which figure: `source` says which of the other parts count. */
export type Metric = {
  source: 'records' | 'events' | 'figures';
  portal?: string;
  module?: string;
  measure?: 'created' | 'reached' | 'average' | 'deleted' | '';
  number?: string;
  field?: string;
  value?: string;
  event?: string;
  figure?: string;
};

/** One value's share of a figure, now and in the compared period. */
export type Part = { key: string; label: string; value: number; previous: number };
export type Split = { key: string; label: string; format: FigureFormat; parts: Part[] };

/** A figure read for a period: ok, hidden (not for this person), gone (no longer exists) or waiting (nothing counted yet). */
export type Reading = {
  state: 'ok' | 'hidden' | 'gone' | 'waiting';
  label: string;
  format: FigureFormat;
  higherIsBetter: boolean;
  value: number | null;
  previous: number | null;
  buckets: string[];
  series: number[];
  parts: Part[];
  /** The first day records were counted, when that is inside the compared time. */
  since: string | null;
  /** Where the records behind it are listed. */
  place: { portal: string; section: string; label: string } | null;
};
export type ReadAnswer = { window: Window; reading: Reading };
export type BehindAnswer = ReadAnswer & { splits: Split[] };
/** What the AI wrote, and the numbers in it that are not in the figures it was given. */
export type Explained = { text: string; unsupported: string[] };

export type ChartKind = 'number' | 'line' | 'bar' | 'parts' | 'list';
export type Widget = { id: string; title: string; chart: ChartKind; metric: Metric };
export type DashboardDraft = {
  name: string;
  description: string;
  widgets: Widget[];
  days: number;
  compare: Compare;
  sharing: 'private' | 'people' | 'team';
  people: string[];
  mail: { every: '' | 'daily' | 'weekly' | 'monthly'; recipients: string[]; summary: boolean };
};
export type SavedDashboard = DashboardDraft & { id: string; owner: string; version: number; updatedAt: string; mayEdit: boolean };
export type Template = { key: string; name: string; description: string; widgets: Widget[] };
export type DashboardsAnswer = { dashboards: SavedDashboard[]; templates: Template[] };

/** A figure on a dashboard; `metric` is null for one this person may not see. */
export type WidgetReading = Reading & { id: string; title: string; chart: ChartKind; metric: Metric | null };
export type ChartNote = { id: string; text: string; date: string; details: string };
export type DashboardData = { dashboard: SavedDashboard; window: Window; widgets: WidgetReading[]; notes: ChartNote[] };
export type NotesAnswer = { window: Window; notes: ChartNote[] };

export type Choice = { value: string; label: string };
/** Everything this person can put on a dashboard. */
export type Catalog = {
  portals: Array<{ id: string; name: string; modules: Array<{ id: string; name: string; fields: Array<{ key: string; label: string; options: Choice[] }>; numbers: Choice[] }> }>;
  figures: Choice[];
  eventSplits: Choice[];
};

export type Insight = {
  /** A missed target, a figure that moved, or one that is new. */
  kind: 'target' | 'change' | 'new';
  title: string;
  format: FigureFormat;
  value: number | null;
  previous: number | null;
  change: number | null;
  good: boolean | null;
  target: number | null;
  metric: Metric;
};
export type InsightsAnswer = { window: Window; insights: Insight[] };
