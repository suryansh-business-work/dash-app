import type { HeartbeatAnswer, Settings } from '../../shared/api.ts';

/** Monday, 21 September 2026, nine o'clock in Greenwich. */
export const START = Date.UTC(2026, 8, 21, 9);

type Deep<T> = { [K in keyof T]?: T[K] extends object ? (T[K] extends unknown[] ? T[K] : Deep<T[K]>) : T[K] };

export function merged<T extends object>(base: T, change: Deep<T> = {}): T {
  const out = { ...base } as Record<string, unknown>;
  for (const [key, value] of Object.entries(change)) {
    const before = out[key];
    const both = [before, value].every((part) => typeof part === 'object' && part !== null && !Array.isArray(part));
    out[key] = both ? merged(before as object, value as object) : value;
  }
  return out as T;
}

const settings: Settings = {
  version: 1, intervalMinutes: 10, syncMinutes: 5, screenshots: { perInterval: 0, random: false, blur: false, maxWidth: 1280, quality: 80, sound: true, inApp: true },
  windowTitles: true, webcam: { enabled: false, corner: 'bottom-right' }, idle: { afterSeconds: 300, pauseMinutes: 15 },
  schedule: { enabled: false, days: ['mon', 'tue', 'wed', 'thu', 'fri'], start: '09:00', stop: '18:00' }, location: { enabled: false, everyMinutes: 15, minMeters: 200 },
  offComputer: { enabled: true, maxDaysBack: 30, reasons: [{ value: 'meeting', label: 'Meeting' }] }, deleteScreenshots: { allowed: true, withinMinutes: 60 }, consentName: false, askAttendance: false,
};
export const settingsOf = (change: Deep<Settings> = {}): Settings => merged(settings, change);

const heartbeat: HeartbeatAnswer = {
  serverNow: START, clockOffsetMs: 0, person: { email: 'ana@acme.example', name: 'Ana Silva', timeZone: 'UTC' }, org: { slug: 'acme', name: 'Acme', login: 'acme' },
  mayRecord: { ok: true, code: null, message: null }, consent: { version: 'c1', accepted: true, acceptedAt: 1 }, settings,
  today: { day: '2026-09-21', endsAt: Date.UTC(2026, 8, 22), targetMs: 28_800_000, activeMs: 0, idleMs: 0, offComputerMs: 0, present: false, dayOff: null },
  presence: { state: 'working', note: '', since: START }, session: null, projectsVersion: 'p1', notices: [], unreadMessages: 0, update: { available: false, required: false, version: null },
};
export const heartbeatOf = (change: Deep<HeartbeatAnswer> = {}): HeartbeatAnswer => merged(heartbeat, change);
