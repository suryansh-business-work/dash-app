/** Engagement: what customers get inside an app or site of the organization (`/o/:org/engagement/...`). */
import { orgApi, request } from '@dashapp/platform-ui';

const base = (org: string) => `${orgApi(org)}/engagement`;

export type EngagementSummary = {
  devices: number;
  people: number;
  platforms: Array<{ platform: string; count: number }>;
  /** Notifications of the last 30 days. */
  sent: number;
  read: number;
  acted: number;
};
export const summaryPath = (org: string) => `${base(org)}/summary`;

export type NoteAction = { id: string; label: string };
export type Notification = { to: string[]; title: string; body: string; link: string; actions: NoteAction[] };
export const sendNotification = (org: string, body: Notification) => request<{ sent: string[]; leftOut: string[] }>(`${base(org)}/notify`, { method: 'POST', body });

export const appKeyPath = (org: string) => `${base(org)}/app-key`;
export const newAppKey = (org: string) => request<{ key: string }>(appKeyPath(org), { method: 'POST', body: {} });
export const removeDevice = (org: string, id: string) => request<unknown>(`${base(org)}/devices/${encodeURIComponent(id)}/remove`, { method: 'POST', body: {} });

/** "Yes, I'll come" becomes the button id "yes-i-ll-come". */
export const actionId = (label: string): string => label.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 40);

/** How many people of an audience (none: everyone) a push would reach, and on which devices. */
export type Reach = { people: number; leftOut: number; withDevice: number; devices: Array<{ platform: string; count: number }> };
export const estimateReach = (org: string, audience: string, platform: string) => request<Reach>(`${base(org)}/reach`, { method: 'POST', body: { audience, platform } });
export type TestAnswer = { sent: string[]; leftOut: string[]; withoutDevice: string[] };
export const testNotification = (org: string, id: string, to: string[]) =>
  request<TestAnswer>(`${orgApi(org)}/notifications/${encodeURIComponent(id)}/test`, { method: 'POST', body: { to } });

/** What people did with a pop-up or an in-app message, counted once per person. */
export type PopupCount = { key: string; people: number; shown: number; clicked: number; closed: number; clickRate: number; closeRate: number };
export type PopupReport = { id: string; title: string; total: PopupCount | null; days: PopupCount[]; platforms: PopupCount[]; devices: PopupCount[] };
export const popupReportPath = (org: string, id: string) => `${orgApi(org)}/popups/${encodeURIComponent(id)}/report`;
