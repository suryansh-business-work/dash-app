/** Sample answers of the Agents API for the page tests. */
import type { FlowGraph } from '@dashapp/platform-ui';
import { record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { act } from '@testing-library/react';
import type { ReactElement } from 'react';
import { useLocation } from 'react-router-dom';
import type { Bot, BotDetail, BotReport, BusinessNumber, Chat, ChatDetail, Ends, Line, LogRow, Run, Template, Values, WaitingChat, WaitingChats } from './api.ts';

export const admin = sessionAs('agents', 'admin', 'asha@acme.com');
export const member = sessionAs('agents', 'member', 'max@acme.com');
export const API = '/api/o/acme';
export const NUMBER = '+919800000000';
const AT = '2026-12-10T10:00:00Z';

export const graph: FlowGraph = {
  nodes: [
    { id: 'start', kind: 'trigger', x: 20, y: 20, config: {} },
    { id: 'menu', kind: 'buttons', x: 20, y: 140, config: { text: 'How can we help?', options: 'Prices\nHours' } },
  ],
  edges: [{ from: 'start', exit: 'next', to: 'menu' }],
};

export const botRecord = (values: Values = {}, id = 'b1') => record({
  name: 'Front desk', status: 'draft', description: null, keywords: null, match: 'contains', interrupts: null, numbers: [NUMBER], testMode: null, testContacts: null, takeoverHours: null, ...values,
} as Parameters<typeof record>[0], { id });

export const bot = (values: Values = {}, over: Partial<Bot> = {}): Bot => ({ ...botRecord(values), stats: { runs: 12, active: 2, failed: 1, lastAt: AT }, issues: 0, published: null, ...over });

export const botDetail = (values: Values = {}, over: Partial<BotDetail> = {}): BotDetail => ({ bot: botRecord(values), graph, issues: [], published: null, draft: null, ...over });

export const number = (values: Values = {}, over: Partial<BusinessNumber> = {}): BusinessNumber => ({
  ...record({ number: NUMBER, label: 'Shop', provider: 'meta', connection: 'c1', active: true, defaultBot: null, ...values } as Parameters<typeof record>[0], { id: 'n1' }),
  bots: [{ id: 'b1', name: 'Front desk', status: 'live', testMode: false, keywords: ['hi'] }], chats: 3, ...over,
});

export const template = (over: Partial<Template> = {}): Template => ({
  id: 't1', name: 'welcome_back', templateId: '77', language: 'en', category: 'utility', status: 'approved', reason: '', header: 'image', headerText: '', body: 'Hello {{1}} from {{2}}',
  footer: '', buttons: '', variables: 2, variableNames: ['name'], connection: 'c1', connectionName: 'Shop', file: true, sendable: true, ...over,
});

export const chat = (over: Partial<Chat> = {}): Chat => ({
  id: 'c1', number: NUMBER, phone: '+919876543210', name: 'Ravi', lastInAt: AT, lastAt: AT, lastText: 'Hello', lastBy: 'contact', quiet: false, quietUntil: null, quietWhy: '',
  quietBy: '', waiting: false, waitingSince: null, waitingWhy: '', freeTextUntil: '2026-12-11T10:00:00Z', ...over,
});

export const waits = (over: Partial<WaitingChat> = {}): WaitingChat => ({
  id: 'c1', name: 'Ravi', phone: '+919876543210', why: 'handover', since: AT, note: 'Wants a refund', new: true, ...over,
});
export const waiting = (items = [waits()]): WaitingChats => ({ items, total: items.length, new: items.filter((c) => c.new).length });

export const line = (seq: number, over: Partial<Line> = {}): Line => ({
  seq, at: AT, by: 'contact', who: 'Ravi', kind: 'text', text: `Message ${seq}`, choices: [], mediaUrl: '', mediaType: '', run: '', status: '', error: '', ...over,
});

export const run = (over: Partial<Run> = {}): Run => ({
  id: 'r1', chat: 'c1', number: NUMBER, phone: '+919876543210', name: 'Ravi', bot: 'b1', botName: 'Front desk', test: false, startedBy: 'message', starter: '', status: 'waiting-reply',
  steps: 4, result: '', error: '', startedAt: AT, updatedAt: AT, endedAt: null, dueAt: '2026-12-11T10:00:00Z', ...over,
});

export const detail = (over: Partial<ChatDetail> = {}): ChatDetail => ({
  chat: chat(), contact: { id: 'p1', name: 'Ravi', tags: ['vip'], optedOut: false, notes: '' }, refused: '', quietHours: 4, runs: [], lines: [line(5), line(6, { by: 'bot', text: 'Hi!', status: 'read' })],
  more: false, ...over,
});

export const ends = (over: Partial<Ends> = {}): Ends => ({
  started: 10, completed: 5, handover: 2, abandoned: 1, failed: 1, stopped: 0, active: 1, rate: 77.8, avgSeconds: 200, avgSteps: 4, ...over,
});
export const report = (over: Partial<BotReport> = {}): BotReport => ({
  from: '2026-12-09', to: '2026-12-10', totals: { ...ends(), people: 8, chats: 9 },
  days: [{ ...ends({ started: 0, completed: 0, handover: 0, abandoned: 0, failed: 0, active: 0 }), date: '2026-12-09' }, { ...ends(), date: '2026-12-10' }],
  bots: [{ ...ends(), id: 'b1', name: 'Front desk', people: 8 }], ai: { calls: 6, failed: 1, avgMs: 1840, tokens: 5200 }, steps: null, ...over,
});

export const logRow = (over: Partial<LogRow> = {}): LogRow => ({
  id: 'l1', at: AT, type: 'started', note: 'Hello', bot: 'b1', botName: 'Front desk', number: NUMBER, phone: '+919876543210', name: 'Ravi', chat: 'c1', run: 'r1', by: '', ...over,
});

/** A stand-in for the browser's EventSource (jsdom has none). */
export class FakeStream extends EventTarget {
  static all: FakeStream[] = [];
  static readonly CLOSED = 2;
  readyState = 0;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(readonly url: string) { super(); FakeStream.all.push(this); }
  close() { this.readyState = 2; }
  tell(event: string, data: unknown) { act(() => { this.dispatchEvent(new MessageEvent(event, { data: JSON.stringify(data) })); }); }
}

function Where() {
  const at = useLocation();
  return <output aria-label="address">{`${at.pathname}${at.search}`}</output>;
}

/** Renders a page with the address it is at (`screen.getByLabelText('address')`). */
export const renderAt = (ui: ReactElement, path = '/o/acme', session = admin) => renderPage(<>{ui}<Where /></>, { session, path });
