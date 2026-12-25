/** The WhatsApp connections, templates on their way to approval, and scenarios (server/src/whatsapp_routes.rs). */
import { orgApi, type PortalRecord, request } from '@dashapp/platform-ui';
import type { ChatLook } from './deskApi.ts';

const at = (org: string) => `${orgApi(org)}/whatsapp`;
const enc = encodeURIComponent;

// ---- Connections ----

export type Account = {
  id: string;
  name: string;
  provider: string;
  works: boolean;
  problem: string;
  isDefault: boolean;
  balance: { amount: number; currency: string; low: boolean; at: string | null } | null;
  /** What its provider can be asked. */
  tells: { number: boolean; balance: boolean; status: boolean };
  /** `reads` and `writes`: why its templates cannot be read or sent for approval from here; empty when they can. */
  templates: { count: number | null; at: string | null; error: string; reads: string; writes: string };
};
export type Line = { id: string; state: 'ok' | 'warn' | 'bad' | 'info'; label: string; detail: string };
export type Look = { account: Account; number: Line[]; checks: Line[] };

export const accountsPath = (org: string) => `${at(org)}/accounts`;
const account = <T>(org: string, id: string, action: string) => request<T>(`${accountsPath(org)}/${enc(id)}/${action}`, { method: 'POST', body: {} });
export const lookAt = (org: string, id: string) => account<Look>(org, id, 'look');
export const askDeliveries = (org: string, id: string) => account<{ asked: number; news: number }>(org, id, 'reconcile');
export const readTemplates = (org: string, id: string) => account<{ count: number; busy: boolean }>(org, id, 'templates');

// ---- Approval ----

export const submitTemplate = (org: string, id: string, connection: string) =>
  request<PortalRecord>(`${at(org)}/templates/${enc(id)}/submit`, { method: 'POST', body: { connection } });
export const deleteAtProvider = (org: string, id: string) => request<{ deleted: boolean }>(`${at(org)}/catalogue/${enc(id)}`, { method: 'DELETE' });

// ---- Scenarios ----

export type ScenarioBody = {
  name: string;
  event: string;
  enabled: boolean;
  template: string;
  vars: Record<string, string>;
  mediaUrl: string;
  audience: string;
  numbers: string;
};
/** `waiting`: its ready-made template is not approved yet, and what WhatsApp said about it. */
export type Scenario = ScenarioBody & {
  waiting?: { status: string; note: string } | null;
  id: string; version: number; templateName: string; sent: number; lastAt: string | null; updatedAt: string; updatedBy: string | null };
/** `ready`: its ready-made text with sample values. `byEmail`: it only says an email address, and the number is the one Customers has for it. */
export type Happening = { id: string; group: string; label: string; ready: string; byEmail?: boolean; vars: Array<{ key: string; label: string; sample: string }> };
export type Scenarios = { items: Scenario[]; happenings: Happening[]; picture: string };
export type ScenarioLook = { preview: ChatLook | null; errors: Record<string, string>; warnings: string[] };

export const scenariosPath = (org: string) => `${at(org)}/scenarios`;
export const previewScenario = (org: string, body: ScenarioBody) => request<ScenarioLook>(`${scenariosPath(org)}/preview`, { method: 'POST', body });
/** A new one, or (with the one that was read) a changed one. */
export const saveScenario = (org: string, scenario: ScenarioBody, was?: Scenario) =>
  was
    ? request<Scenarios>(`${scenariosPath(org)}/${enc(was.id)}`, { method: 'PUT', body: { version: was.version, scenario } })
    : request<Scenarios>(scenariosPath(org), { method: 'POST', body: scenario });
/** Sends the ready-made text of a happening for approval and makes its scenario. */
export const setUpReady = (org: string, event: string, connection: string) => request<Scenarios>(`${scenariosPath(org)}/ready`, { method: 'POST', body: { event, connection } });
export const saveScenarioPicture = (org: string, picture: string) => request<Scenarios>(`${scenariosPath(org)}/picture`, { method: 'PUT', body: { picture } });
export const deleteScenario = (org: string, id: string) => request<Scenarios>(`${scenariosPath(org)}/${enc(id)}`, { method: 'DELETE' });
