/** The Slack workspace's own routes: what the bot may do, its channels, and what was said in them. */
import { orgApi, type PortalRecord, request, withQuery } from '@dashapp/platform-ui';

const at = (org: string) => `${orgApi(org)}/slack`;
const enc = encodeURIComponent;

export type Permission = { scope: string; what: string; needed: boolean; granted: boolean };
export type Workspace = { team: string; bot: string; permissions: Permission[]; readAt: string | null; error: string; more: boolean };
export type Synced = Workspace & { channels: number; skipped: string[] };
export const workspacePath = (org: string) => `${at(org)}/workspace`;
export const syncWorkspace = (org: string) => request<Synced>(workspacePath(org), { method: 'POST', body: {} });

export type ChannelChange = { name?: string; topic?: string; private?: boolean; emails?: string[] };
export type ChannelAction = 'join' | 'rename' | 'topic' | 'invite' | 'archive';
export type Changed = { record: PortalRecord | null; note?: string | null; invited?: number | null };
export const createChannel = (org: string, body: ChannelChange) => request<Changed>(`${at(org)}/channels`, { method: 'POST', body });
export const changeChannel = (org: string, id: string, action: ChannelAction, body: ChannelChange = {}) =>
  request<Changed>(`${at(org)}/channels/${enc(id)}/do/${action}`, { method: 'POST', body });

export type SlackLine = {
  ts: string; who: string; app: boolean; mine: boolean; text: string; replies: number; edited: boolean; files: string[]; event: boolean;
};
export type SlackHistory = { items: SlackLine[]; next: string };
export const historyPath = (org: string, id: string, thread: string, before = '') =>
  withQuery(`${at(org)}/channels/${enc(id)}/history`, new URLSearchParams({ thread, before }).toString());
export const editLine = (org: string, id: string, ts: string, text: string) =>
  request<Changed>(`${at(org)}/channels/${enc(id)}/messages/${enc(ts)}`, { method: 'PUT', body: { text } });
export const deleteLine = (org: string, id: string, ts: string) =>
  request<Changed>(`${at(org)}/channels/${enc(id)}/messages/${enc(ts)}`, { method: 'DELETE' });
