/** Sample answers of the Time Tracker's server, and helpers the page tests share. */
import type { PortalDefinition } from '@dashapp/platform-ui';
import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type {
  Bill, BilledProject, Claim, ConsentText, Day, Days, Device, Interval, Line, Link, LivePerson, Me, MyClaims, Release, ReleaseFile, Report, Roster, RosterPerson, SavedSettings, Settings, Setup, Total, Tracked,
} from '../api.ts';

export const H = 3_600_000;
export const MIN = 60_000;
/** Noon of a day, in UTC. */
export const at = (day: string, hour = 12) => Date.parse(`${day}T${String(hour).padStart(2, '0')}:00:00Z`);
export const ME = 'asha@acme.com';

export const consentText = (extra: Partial<ConsentText> = {}): ConsentText => ({
  version: 'v1', title: 'What Acme Corp records', text: 'We bill by the hour.', facts: [{ key: 'counts', text: 'Keys and clicks are counted.' }, { key: 'shots', text: 'One screenshot in ten minutes.' }], own: 'We bill by the hour.', policy: null, ...extra,
});
export const device = (extra: Partial<Device> = {}): Device => ({
  id: 'd1', email: ME, person: 'Asha Rao', name: 'ASHA-PC', platform: 'win32', osName: 'Windows', osVersion: '11', arch: 'x64', appVersion: '1.2.0', cpuModel: 'Ryzen 5', memoryMb: 16_384,
  resolution: '1920x1080', screens: 2, timeZone: 'UTC', online: true, state: 'recording', lastSeenAt: Date.now(), createdAt: at('2026-03-01'), clockOffsetMs: 0, waiting: 0, ...extra,
});
export const grant = (extra: Partial<Tracked['access']> = {}): Tracked['access'] => ({
  email: ME, name: 'Asha Rao', active: true, manager: '', targetMinutes: null, days: null, timeZone: 'UTC', ownTimeZone: '', note: '', invitedAt: at('2026-03-01'), invitedBy: 'olaf@acme.com', endedAt: null, ...extra,
});
export const nobody = (extra: Partial<Me> = {}): Me => ({ email: ME, name: 'Asha Rao', leads: false, manages: false, offComputer: true, login: '', access: null, ...extra });
export const tracked = (extra: Partial<Tracked> = {}): Tracked => ({
  ...nobody(), access: grant(), presence: { state: 'working', note: '', since: null }, consent: { ...consentText(), acceptedAt: at('2026-03-02'), nameRequired: false }, consents: [], looks: [], notices: [], unread: 0, devices: [],
  today: { day: '2026-03-09', targetMs: 8 * H, activeMs: 2 * H, idleMs: 0, offComputerMs: H, present: true, dayOff: null }, ...extra,
});
export const boss = (extra: Partial<Me> = {}): Me => nobody({ leads: true, manages: true, ...extra });

export const BREAKS = { lunch: 0, break: 0, meeting: 0, away: 0 };
export const line = (day: string, extra: Partial<Line> = {}): Line => ({ day, status: 'done', targetMs: 8 * H, activeMs: 8 * H, offComputerMs: 0, workedMs: 8 * H, idleMs: H, activity: 89, name: null, breaks: BREAKS, ...extra });
export const total = (extra: Partial<Total> = {}): Total => ({ targetMs: 8 * H, activeMs: 8 * H, offComputerMs: 0, workedMs: 8 * H, idleMs: H, activity: 89, missingMs: 0, overMs: 0, breaks: BREAKS, ...extra });
export const days = (list: Line[], extra: Partial<Days> = {}): Days => ({ days: list, total: total(), today: '2026-03-09', person: { email: ME, name: 'Asha Rao', timeZone: 'UTC' }, ...extra });
export const claim = (extra: Partial<Claim> = {}): Claim => ({
  id: 'c1', person: 'ben@acme.com', name: 'Ben Roy', day: '2026-03-06', from: '14:30', minutes: 45, reason: 'visit', project: null, projectName: null, task: null, taskTitle: null, note: 'Visit at Globex', status: 'pending', decidedBy: '', decisionNote: '',
  createdAt: '2026-03-06T16:00:00Z', ...extra,
});
export const REASONS = [{ value: 'meeting', label: 'Meeting' }, { value: 'visit', label: 'Visit to a client' }];
export const myClaims = (claims: Claim[], extra: Partial<MyClaims> = {}): MyClaims => ({ claims, enabled: true, maxDaysBack: 14, reasons: REASONS, access: true, ...extra });
export const interval = (extra: Partial<Interval> = {}): Interval => ({ startedAt: at('2026-03-06', 9), endedAt: at('2026-03-06', 9) + 10 * MIN, activeMs: 9 * MIN, idleMs: MIN, keys: 120, clicks: 30, project: 'Website', apps: [{ name: 'Editor', ms: 9 * MIN }], ...extra });
export const oneDay = (extra: Partial<Day> = {}): Day => ({
  day: line('2026-03-06'), sessions: [], apps: [], screenshots: [], intervals: [], places: [], claims: [], attendance: null, person: { email: ME, name: 'Asha Rao', timeZone: 'UTC' }, detailsGone: false, mayDelete: true, ...extra,
});
export const livePerson = (extra: Partial<LivePerson> = {}): LivePerson => ({
  email: 'ben@acme.com', name: 'Ben Roy', online: true, state: 'recording', presence: { state: 'working', note: '', since: null }, lastSeenAt: Date.now(), appVersion: '1.2.0', connected: true,
  session: { startedAt: at('2026-03-09', 9), project: 'Website', task: 'Homepage', note: '' }, today: line('2026-03-09', { workedMs: 2 * H }), timeZone: 'UTC', ...extra,
});
export const rosterPerson = (extra: Partial<RosterPerson> = {}): RosterPerson => ({ ...grant({ email: 'ben@acme.com', name: 'Ben Roy' }), consentAt: at('2026-03-02'), consentName: '', devices: 1, lastSeenAt: Date.now(), ...extra });
export const WORK = { days: ['mon', 'tue', 'wed', 'thu', 'fri'], targetMinutes: 480 };
export const roster = (people: RosterPerson[] = [rosterPerson()], extra: Partial<Roster> = {}): Roster => ({ people, mayEdit: true, work: WORK, ...extra });
export const report = (extra: Partial<Report> = {}): Report => ({
  from: '2026-03-01', to: '2026-03-31', people: [{ email: 'ben@acme.com', name: 'Ben Roy', days: [line('2026-03-06')], total: total() }], days: [line('2026-03-06')], total: total(),
  projects: [{ id: 'p1', name: 'Website', ms: 6 * H }, { id: '', name: '', ms: 2 * H }], apps: [{ id: 'Editor', name: 'Editor', ms: 5 * H }], ...extra,
});
export const billed = (extra: Partial<BilledProject> = {}): BilledProject => ({
  id: 'p1', name: 'Website', client: 'Globex', people: [{ email: 'ben@acme.com', name: 'Ben Roy', ms: 10 * H, rate: 50, amount: 500 }], ms: 10 * H, billable: true, unpriced: false, rate: 50, amount: 500,
  budgetHours: null, budgetAmount: null, usedMs: 20 * H, usedAmount: 1000, ...extra,
});
export const bill = (projects: BilledProject[], extra: Partial<Bill> = {}): Bill => ({
  currency: 'EUR', projects, ms: 12 * H, billableMs: 10 * H, amount: 500, rates: [{ email: 'ben@acme.com', name: 'Ben Roy', ms: 0, rate: null, amount: 0 }, { email: 'ida@acme.com', name: 'Ida Moe', ms: 0, rate: 70, amount: 0, pay: 30 }], ...extra,
});
export const SETTINGS: Settings = {
  intervalMinutes: 10, syncMinutes: 5, screenshots: { perInterval: 1, random: true, blur: false, maxWidth: 1600, quality: 70, sound: false, inApp: true }, windowTitles: false, webcam: { enabled: false, corner: 'bottom-right' },
  idle: { afterSeconds: 300, pauseMinutes: 15 }, schedule: { enabled: false, days: [], start: '09:00', stop: '18:00' }, location: { enabled: false, everyMinutes: 15, minMeters: 200 }, offComputer: { enabled: true, maxDaysBack: 14 },
  deleteScreenshots: { allowed: true, withinMinutes: 60 }, keep: { screenshotDays: 30, activityDays: 365 }, work: { ...WORK, recordDaysOff: true }, attendance: true, askAttendance: false, digest: { daily: false, weekly: false, hour: 9, to: [] },
  ownReport: { daily: false, weekly: false, monthly: false, hour: 20 }, billing: { currency: '' }, loginLink: '', consentText: '', consentName: false, consentPolicy: '', breaks: false, defaultProject: '',
};
export const saved = (extra: Partial<SavedSettings> = {}): SavedSettings => ({ settings: SETTINGS, version: 3, consent: consentText(), mayEdit: true, currency: 'EUR', policies: [{ id: 'pol1', name: 'Monitoring at work' }], projects: [{ id: 'p1', name: 'Website' }], ...extra });
export const setup = (extra: Partial<Setup> = {}): Setup => ({
  steps: [{ id: 'settings', done: true }, { id: 'consent', done: false }, { id: 'people', done: false }, { id: 'app', done: false }], hidden: false, consent: consentText(), login: 'acme', releases: 1, ...extra,
});
export const file = (extra: Partial<ReleaseFile> = {}): ReleaseFile => ({ platform: 'win32', arch: 'x64', name: 'time-tracker-1.2.0.exe', url: 'https://files.example.com/tt-1.2.0.exe', size: 90_000_000, sha256: 'a'.repeat(64), ...extra });
export const release = (extra: Partial<Release> = {}): Release => ({ id: 'r2', version: '1.2.0', minimumVersion: '', notes: 'Faster start.\nFewer wake-ups.', published: true, publishedAt: at('2026-03-01'), files: [file()], ...extra });
export const link = (extra: Partial<Link> = {}): Link => ({
  code: 'ABCD-2345', expiresAt: Date.now() + 10 * MIN, email: ME, device: { name: 'ASHA-PC', platform: 'win32', osName: '', appVersion: '1.2.0' },
  orgs: [{ slug: 'acme', name: 'Acme Corp', logo: null, access: true }, { slug: 'beta', name: 'Beta Ltd', logo: null, access: false }], ...extra,
});

export const API = '/api/o/acme';
/** A page with the answers it asks for; `me` goes in front of them. Routes are named without the organization. */
export function open(ui: ReactElement, me: Me, routes: Record<string, unknown> = {}, path?: string) {
  const all = Object.entries(routes).map(([key, answer]) => [key.includes(' /api') ? key : key.replace(' ', ` ${API}/`), answer]);
  const api = mockApi({ [`GET ${API}/me`]: me, ...Object.fromEntries(all) });
  const view = renderPage(ui, { definition: portal as PortalDefinition, session: sessionAs('tracker', me.manages ? 'admin' : 'member', me.email), path });
  return { ...view, api, sent: (key: string) => api.to(key.replace(' ', ` ${API}/`)) };
}

export const click = (name: string | RegExp, role = 'button') => fireEvent.click(screen.getByRole(role, { name }));
export const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
/** Picks `option` in the select or search field named `label`. */
export async function pick(label: string | RegExp, option: string | RegExp) {
  const field = screen.getByRole('combobox', { name: label });
  fireEvent.mouseDown(field);
  fireEvent.click(within(await screen.findByRole('listbox')).getByRole('option', { name: option }));
}
/** Turns every chart into its table: charts draw nothing in tests. */
export const showTables = () => screen.getAllByRole('button', { name: 'Table' }).forEach((button) => fireEvent.click(button));
/** What the table on the page exports as CSV, after turning on the columns `more`. */
export async function exported(...more: string[]): Promise<string> {
  let file: Blob | undefined;
  vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: (b: Blob) => { file = b; return 'blob:x'; }, revokeObjectURL: () => {} }));
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  if (more.length > 0) {
    click('Columns');
    for (const name of more) fireEvent.click(await screen.findByRole('menuitemcheckbox', { name }));
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  }
  click(/^Export/);
  fireEvent.click(await screen.findByRole('menuitem', { name: /^CSV: this page/ }));
  await waitFor(() => expect(file).toBeDefined());
  return new Promise((resolve) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.readAsText(file!);
  });
}
/** Answers the question a page asks before it does something, and waits until it is gone. */
export async function confirm(name: string) {
  const dialog = await screen.findByRole('dialog', { name: /\?$/ });
  fireEvent.click(within(dialog).getByRole('button', { name }));
  await waitFor(() => expect(dialog).not.toBeInTheDocument());
}
