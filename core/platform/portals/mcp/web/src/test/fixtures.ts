/** Sample answers of the MCP portal's server, and helpers the page tests share. */
import type { PortalDefinition } from '@dashapp/platform-ui';
import { renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { vi } from 'vitest';
import portal from '../../../portal.json';
import type { Asking, Call, CallPage, ConnectInfo, Connection, ConnectionPage, Offer, Rules, Share, SharePage, Tool, ToolList, Usage } from '../api.ts';

export const API = '/api/o/acme/mcp';
export const OFF = 'Acme Corp has turned AI apps (MCP) off.';

export const connect = (extra: Partial<ConnectInfo> = {}): ConnectInfo => ({
  portals: [
    { id: 'hr', name: 'HR', summary: 'People and leave.', url: 'https://hr.example.com/mcp', problem: 'You cannot open HR.' },
    { id: 'crm', name: 'CRM', summary: 'Leads and deals.', url: 'https://crm.example.com/mcp', problem: null },
  ],
  readOnly: false, days: [7, 30, 90], ...extra,
});
export const closed = () => connect({ portals: connect().portals.map((p) => ({ ...p, problem: OFF })) });

export const connection = (extra: Partial<Connection> = {}): Connection => ({
  id: 'c1', name: 'Claude', kind: 'app', person: 'asha@acme.com', portals: ['crm'], access: 'read', status: 'active', expiresAt: '2027-03-01T10:00:00Z', returnsTo: 'claude.ai',
  createdAt: '2026-12-01T10:00:00Z', lastUsedAt: null, mine: true, ...extra,
});
export const connections = (items: Connection[], extra: Partial<ConnectionPage> = {}): ConnectionPage => ({ items, total: items.length, all: true, ...extra });

export const share = (extra: Partial<Share> = {}): Share => ({
  id: 's1', name: 'Orders for Acme', partner: 'Mia at Acme', sharedBy: 'asha@acme.com', sharedByName: 'Asha Rao', portal: 'crm', tools: ['list_records'], access: 'read', status: 'active', days: 30,
  offerEndsAt: '2026-12-08T10:00:00Z', allowedAt: '2026-12-02T10:00:00Z', expiresAt: '2027-01-01T10:00:00Z', createdAt: '2026-12-01T10:00:00Z', lastUsedAt: null, mine: true, ...extra,
});
export const shares = (items: Share[], extra: Partial<SharePage> = {}): SharePage => ({ items, total: items.length, all: true, ...extra });
export const offer = (extra: Partial<Offer> = {}): Offer => ({
  name: 'Orders for Acme', partner: 'Mia at Acme', org: 'Acme Corp', by: { name: 'Asha Rao', email: 'asha@acme.com' }, portal: { id: 'crm', name: 'CRM', summary: 'Leads and deals.' },
  tools: [{ name: 'list_records', about: 'Lists records.', kind: 'read' }, { name: 'create_record', about: 'Adds a record.', kind: 'write' }], access: 'write', days: 30, status: 'waiting',
  offerEndsAt: '2026-12-08T10:00:00Z', expiresAt: null, ...extra,
});

export const tool = (extra: Partial<Tool> = {}): Tool => ({ name: 'move_lead', description: 'Moves a lead to a stage.\nSays why.', inputSchema: {}, kind: 'write', managers: true, generic: false, ...extra });
export const tools = (): ToolList => ({
  common: [
    tool({ name: 'list_records', description: 'Lists records.', kind: 'read', managers: false, generic: true }),
    tool({ name: 'delete_record', description: 'Deletes a record.', kind: 'confirm', managers: false, generic: true }),
  ],
  portals: [{ id: 'crm', name: 'CRM', at: '2026-12-01T10:00:00Z', tools: [tool({
    inputSchema: {
      type: 'object', required: ['org', 'id', 'stage'],
      properties: { note: { type: ['string', 'null'], description: 'Why.' }, org: { type: 'string', description: 'The organization.' }, id: { type: 'string' }, stage: { $ref: '#/$defs/Stage' } },
      $defs: { Stage: { enum: ['new', 'won'], type: 'string' } },
    },
  })] }],
});

export const call = (extra: Partial<Call> = {}): Call => ({
  id: 'e1', at: '2026-12-10T10:00:00Z', portal: 'crm', person: 'asha@acme.com', client: 'Claude', connection: 'c1', tool: 'move_lead', kind: 'write', module: 'leads', reason: 'The client signed.',
  error: null, ok: true, operator: false, ms: 120, ...extra,
});
export const calls = (items: Call[], extra: Partial<CallPage> = {}): CallPage => ({ items, total: items.length, page: 1, pageSize: 25, all: true, keptDays: 180, ...extra });

const untold = { measured: 0, read: 0, written: 0, cost: null };
export const usage = (extra: Partial<Usage> = {}): Usage => ({
  days: 30, total: { ...untold, calls: 40, failed: 4, ms: 1500, people: 2 }, perDay: [{ ...untold, day: '2026-12-09', calls: 10, failed: 1, ms: 90 }, { ...untold, day: '2026-12-10', calls: 30, failed: 3, ms: 90 }],
  tools: [{ ...untold, portal: 'crm', name: 'move_lead', calls: 40, failed: 4, ms: 1500 }], currency: '', people: [{ ...untold, name: 'asha@acme.com', calls: 40, failed: 4, ms: 1500 }],
  portals: [{ ...untold, name: 'crm', calls: 40, failed: 4, ms: 1500 }], clients: [{ ...untold, name: 'Claude', calls: 40, failed: 4, ms: 1500 }], all: true, ...extra,
});

export const rules = (extra: Partial<Rules> = {}): Rules => ({
  enabled: true, readOnly: false, portals: null, blockedTools: [], who: 'admins', perHour: 1000, trustedHosts: [], version: 0, savedBy: null, savedAt: null, ...extra,
});

export const asking = (extra: Partial<Asking> = {}): Asking => ({
  app: { name: 'Claude', place: 'claude.ai' }, portal: { id: 'crm', name: 'CRM', summary: 'Leads and deals.' }, person: { email: 'asha@acme.com', name: 'Asha Rao' }, write: true, days: 90,
  orgs: [{ slug: 'acme', name: 'Acme Corp', role: 'admin', problem: null, readOnly: false }, { slug: 'beta', name: 'Beta Ltd', role: 'member', problem: 'Beta Ltd has turned AI apps (MCP) off.', readOnly: false }], ...extra,
});

export const show = (ui: ReactElement, role: 'admin' | 'member' = 'admin') => renderPage(ui, { definition: portal as PortalDefinition, session: sessionAs('mcp', role) });

/** A clipboard that keeps what was copied; `works: false` refuses. */
export function clipboard(works = true) {
  const writeText = vi.fn(() => (works ? Promise.resolve() : Promise.reject(new Error('no'))));
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  return writeText;
}

export const click = (name: string | RegExp, role = 'button') => fireEvent.click(screen.getByRole(role, { name }));
export const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
/** Picks `option` in the select field named `label`. */
export async function pick(label: string | RegExp, option: string | RegExp) {
  fireEvent.mouseDown(screen.getByRole('combobox', { name: label }));
  fireEvent.click(within(await screen.findByRole('listbox')).getByRole('option', { name: option }));
}
