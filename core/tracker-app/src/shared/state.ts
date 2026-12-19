import type { ConsentText, Notice, Org, Person, Platform, Presence, PresenceState, Project, Settings, Today } from './api.ts';

export type ThemeChoice = 'light' | 'dark' | 'system';
/** What the person chose on this computer. */
export type Prefs = {
  theme: ThemeChoice; sound: boolean; openAtLogin: boolean; login: string;
  /** How the progress of the day is drawn. */
  progress: 'bar' | 'ring';
  /** Closing the window leaves the app in the tray; else it quits. */
  background: boolean;
  /** A newer version is downloaded by itself; installing it stays the person's decision. */
  autoUpdate: boolean;
  /** How solid the window is, in percent. */
  opacity: number;
};

export type PauseReason = 'person' | 'idle' | 'locked' | 'sleep' | 'offline' | 'presence';

/** A login page with its pictures as data addresses: a window of the app never loads anything from the network. */
export type Look = {
  /** The organization's link; '' for the standard page. */
  link: string;
  name: string; heading: string; text: string;
  image: string | null; imageDark: string | null; imageAlt: string; imageRight: boolean;
  panelTitle: string; panelText: string;
  brandColor: string | null; logo: string | null; support: string;
};

export type PairingState = {
  status: 'starting' | 'waiting' | 'denied' | 'expired' | 'failed' | 'update-required';
  userCode: string; portalUrl: string; expiresAt: number; browserOpened: boolean; message: string;
};

export type PermissionKind = 'screen' | 'accessibility' | 'camera' | 'location';
export type Permission = { kind: PermissionKind; state: 'granted' | 'missing' | 'unknown' };

export type UpdateState = {
  status: 'none' | 'checking' | 'available' | 'downloading' | 'ready' | 'failed';
  version: string | null; notes: string; required: boolean;
  /** 0 to 100 while downloading. */
  progress: number;
  /** The file has a checksum, so the app may fetch and open it. Without one the person downloads it from the portal. */
  inApp: boolean;
  checkedAt: number | null;
};

export type Recording = {
  state: 'stopped' | 'recording' | 'paused';
  pause: PauseReason | null;
  /** The person sits still at the moment; this time counts as idle. */
  idle: boolean;
  startedAt: number | null;
  /** Active time of this session, without idle and paused time. */
  activeMs: number;
  project: string | null; task: string | null; note: string;
  keys: number; clicks: number;
  lastShotAt: number | null;
};

/** One line for the person about something the app did by itself; `at` tells two equal ones apart. */
export type Told = { key: string; text: string; at: number };

/** Everything a window shows. The main process sends a new one after each change; windows keep no copy of their own. */
export type Snapshot = {
  version: string;
  platform: Platform;
  /** This computer's clock when the state was made. */
  now: number;
  prefs: Prefs;
  /** The system has a key store, so the sign-in survives a restart. */
  keyStore: boolean;
  /** The queue could not be written to the disk. */
  diskFull: boolean;
  phase: 'signed-out' | 'waiting' | 'consent' | 'ready';
  look: Look | null;
  pairing: PairingState | null;
  /** Why the person was signed out, when not by their own choice. */
  signedOut: string | null;
  account: { person: Person; org: Org } | null;
  online: boolean;
  serverOffsetMs: number;
  mayRecord: { ok: boolean; code: string | null; message: string | null };
  consent: ConsentText | null;
  settings: Settings | null;
  today: Today | null;
  presence: Presence | null;
  projects: Project[];
  /** The project that gets the time of who chose none. */
  defaultProject: string | null;
  recording: Recording;
  /** What was worked on last, for the next start. */
  work: { project: string | null; task: string | null; note: string };
  waiting: { intervals: number; screenshots: number };
  lastSentAt: number | null;
  notices: Notice[];
  unread: number;
  permissions: Permission[];
  update: UpdateState;
  told: Told | null;
  /** The person closed the window while time is recorded: ask what to do. */
  closing: boolean;
};

export type { PresenceState };
