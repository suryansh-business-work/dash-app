/** Sample answers of the Support API for the page tests. */
import { record, sessionAs } from '@dashapp/platform-ui/testing';
import type { FileValue, PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { act } from '@testing-library/react';
import { vi } from 'vitest';
import type { SupportSettings, TicketDetail } from './api.ts';
import portal from '../../portal.json';

/** The portal's own definition: the choices its pages read (`useChoices`). */
export const definition = portal as unknown as PortalDefinition;

export const agent = sessionAs('support', 'member', 'agent@acme.com');
export const owner = sessionAs('support', 'owner', 'owner@acme.com');
export const API = '/api/o/acme/support';
export const M = (module: string) => `/api/o/acme/m/${module}`;
export const page = (items: PortalRecord[]) => ({ items, total: items.length, page: 1, pageSize: 100 });

export const ticket = record(
  { ticketNo: 'ST-ABC123', subject: 'Refund not received', customer: 'Asha', email: 'asha@example.com', channel: 'email', category: 'billing', priority: 'high', status: 'open', lastMessageAt: '2026-12-10T10:00:00Z' },
  { id: 't1', version: 2 },
);

export function ticketAnswer(over: Partial<TicketDetail> = {}, values: Record<string, unknown> = {}): TicketDetail {
  return {
    ticket: { ...ticket, values: { ...ticket.values, ...values } },
    ticketNo: 'ST-ABC123',
    replies: [
      record({ ticket: 't1', author: 'Asha', role: 'customer', body: 'I was charged twice.' }, { id: 'r1' }),
      record({ ticket: 't1', author: 'agent@acme.com', role: 'note', body: 'Checked the ledger.' }, { id: 'r2' }),
    ],
    sla: { state: 'on-track', dueAt: '2026-12-10T14:00:00Z', firstResponseAt: null, hours: 4 },
    resolve: { state: 'on-track', dueAt: '2026-12-11T10:00:00Z', hours: 24 },
    reopen: { days: 3, deadline: null, expired: false },
    ...over,
  };
}

export const settings: SupportSettings = {
  sla: { urgent: 1, high: 4, medium: 24, low: 72 },
  promises: { urgent: 8, high: 24, medium: 72, low: 168, off: [], warnings: true, escalate: true },
  reopenDays: 3,
  utcOffsetMinutes: 330,
  customerWhatsapp: false,
  callbackAiCheck: false,
  publicHelp: false,
  helpExtras: [],
  chatAi: false,
  chatWelcome: 'Hi! How can we help?',
  chatAgents: [],
  chatAiAfter: 0,
  chatIdleMinutes: 0,
  chatTranscript: false,
  chatHours: { on: false, zone: 'Asia/Kolkata', days: [0, 1, 2, 3, 4, 5, 6].map((n) => ({ open: n < 5, from: '09:00', to: '18:00' })), offline: 'We are away right now.' },
  problem: {
    categories: [
      { key: 'BUG', label: 'Bug', active: true, sortOrder: 0 },
      { key: 'IDEA', label: 'Idea', active: true, sortOrder: 1 },
      { key: 'OLD', label: 'Old', active: false, sortOrder: 2 },
    ],
    question: "What's going on?",
    hint: 'At least 10 characters.',
    minLength: 10,
    screenshots: true,
    maxScreenshots: 5,
  },
  learning: {
    maxVideoMb: 100, formats: ['mp4', 'mov', 'webm', 'm4v'], minSeconds: 0, maxSeconds: 900, vertical: false, thumbnail: false,
    description: false, comments: true, share: true, download: false, save: true, rating: true, insights: true,
  },
  canEdit: false,
};

/** A queue's table: its route and an answer. */
export const T = (module: string) => `POST ${API}/table/${module}`;
export const rows = (items: PortalRecord[], total = items.length) => ({ items, total });
/** The last query a table sent: its search, filters and order. */
export const lastQuery = (api: { to: (key: string) => Array<{ body: unknown }> }, module: string) => api.to(T(module)).at(-1)?.body as Record<string, unknown>;

/** A stand-in for the browser's live connection (jsdom has none): tests open it and send events by hand. */
export class FakeEvents extends EventTarget {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;
  static all: FakeEvents[] = [];
  readyState = 0;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor() {
    super();
    FakeEvents.all.push(this);
  }
  close() { this.readyState = 2; }
}
/** Puts `FakeEvents` in place for one test; the answer sends an event on the page's connection. */
export function stubEvents() {
  FakeEvents.all = [];
  vi.stubGlobal('EventSource', FakeEvents);
  return (event: string, data: unknown) => act(() => { FakeEvents.all.at(-1)!.dispatchEvent(new MessageEvent(event, { data: JSON.stringify(data) })); });
}

/** Uploads answer with `file`; the answer lists the addresses they went to. */
export function stubUploads(file: FileValue): string[] {
  const sent: string[] = [];
  vi.stubGlobal('XMLHttpRequest', class {
    status = 200;
    responseText = JSON.stringify(file);
    upload = {};
    onload: (() => void) | null = null;
    open(_method: string, url: string) { sent.push(url); }
    setRequestHeader() { /* not needed */ }
    send() { setTimeout(() => this.onload?.(), 0); }
  });
  return sent;
}

/** Counts the sounds played. */
export function stubSound() {
  const played = { count: 0, closed: 0 };
  const node = { connect: (next: unknown) => next };
  vi.stubGlobal('AudioContext', class {
    currentTime = 0;
    destination = {};
    createOscillator() {
      const tone = { ...node, frequency: { value: 0 }, onended: null as (() => void) | null, start: () => { played.count += 1; }, stop: () => tone.onended?.() };
      return tone;
    }
    createGain() { return { ...node, gain: { value: 0 } }; }
    close() { played.closed += 1; return Promise.resolve(); }
  });
  return played;
}
