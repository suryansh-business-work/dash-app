/** Sample answers of the AI API for the page tests. */
import type { PortalDefinition } from '@dashapp/platform-ui';
import { renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import type { ReactElement } from 'react';
import { vi } from 'vitest';
import portal from '../../portal.json';
import type { Allowance, Budget, CallDetail, CallRow, Day, FeatureRow, Group, PromptDetail, PromptRow, Totals } from './api.ts';

export const admin = sessionAs('ai', 'admin', 'dev@acme.com');
export const member = sessionAs('ai', 'member', 'asha@acme.com');
export const API = '/api/o/acme';
/** A page of a list, as the module API and the portal's own lists answer it. */
export const pageOf = <T,>(items: T[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
/** A clipboard (jsdom has none); answers the spy that hears what is copied. */
export const clipboard = () => {
  const writeText = vi.fn((_: string) => Promise.resolve());
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  return writeText;
};
export const FAILED = { status: 500, body: { error: 'Something went wrong on our side. Try again.' } };

/** Shows a page of the AI portal, as an admin unless `session` says otherwise. `query` is the page's address (`?prompt=p1`). */
export const show = (ui: ReactElement, { session = admin, query = '' } = {}) =>
  renderPage(ui, { session, definition: portal as PortalDefinition, path: `/o/acme${query}` });

export const totals = (over: Partial<Totals> = {}): Totals => ({
  calls: 120, successCalls: 110, failedCalls: 6, skippedCalls: 4, errorRate: 5, promptTokens: 90000, completionTokens: 30000,
  totalTokens: 120000, costUsd: 3.25, avgDurationMs: 1450, activeUsers: 7, unpricedCalls: 0, ...over,
});

export const days = (n = 3): Day[] => Array.from({ length: n }, (_, i) => ({
  date: `2026-12-0${i + 1}`, calls: i, successCalls: i, failedCalls: 0, skippedCalls: 0, totalTokens: i * 100, costUsd: i * 0.5, avgDurationMs: 900, activeUsers: i ? 1 : 0,
}));

export const group = (key: string, over: Partial<Group> = {}): Group => ({
  key, name: key, calls: 10, skippedCalls: 0, failedCalls: 1, failureRate: 10, totalTokens: 1000, costUsd: 0.5, avgDurationMs: 800, lastAt: '2026-12-02T10:00:00Z', ...over,
});

export const feature = (over: Partial<FeatureRow> = {}): FeatureRow => ({
  id: 'f1', key: 'support.reply', name: 'Support reply', area: 'support', enabled: true, model: 'gpt-4o-mini', description: 'Drafts replies to tickets.',
  whenOff: 'Replies are written by hand.', switchedBy: null, switchedAt: null, version: 1,
  prompts: [{ id: 'p1', title: 'Reply system prompt', role: 'system', edited: true, inLibrary: true }],
  calls: 40, failedCalls: 2, skippedCalls: 1, promptTokens: 3000, completionTokens: 1000, totalTokens: 4000, costUsd: 0.000360, avgDurationMs: 700,
  unpricedCalls: 0, lastCalledAt: '2026-12-02T10:00:00Z', ...over,
});

export const allowance = (over: Partial<Allowance> = {}): Allowance => ({
  scope: 'person', key: 'asha@acme.com', limitUsd: 5, limitTokens: null, bonusUsd: 0, usedUsd: 4.2, usedTokens: 1000, calls: 12, blockedCalls: 0,
  percent: 84, state: 'near', custom: false, note: '', lastAt: '2026-12-02T10:00:00Z', ...over,
});

/** The organization's budget; members read only part of it. */
export const budget = (over: Partial<Budget> = {}): Budget => ({
  limitUsd: 20, warnPercent: 80, usedUsd: 5, percent: 25, state: 'ok', month: '2026-12', resetsAt: '2026-12-31T18:30:00Z', ...over,
});

export const call = (over: Partial<CallRow> = {}): CallRow => ({
  id: 'u1', at: '2026-12-02T10:00:00Z', status: 'success', task: 'support.reply', feature: 'f1', featureName: 'Support reply', model: 'gpt-4o-mini', provider: 'openai',
  person: 'asha@acme.com', channel: 'web', app: 'support', tokens: 130, tokensIn: 100, tokensOut: 30, costUsd: 0.02, priced: true, durationMs: 900, error: '', ...over,
});
export const callDetail = (over: Partial<CallDetail> = {}): CallDetail => ({
  ...call(), system: null, request: null, answer: null, device: 'iPhone', agent: null, httpStatus: null, prompt: null, reported: false, ...over,
});

export const prompt = (over: Partial<PromptRow> = {}): PromptRow => ({
  id: 'p1', version: 3, title: 'Cold email', key: null, kind: 'library', role: 'user', category: 'sales', description: 'First mail to a lead.', model: 'gpt-4o-mini', status: 'approved',
  owner: 'asha@acme.com', tags: ['mail'], prompt: 'Write to {{name}}', variables: ['name'], tokens: 5, edited: false, archived: false, updatedAt: '2026-12-01T10:00:00Z', updatedBy: 'asha@acme.com',
  canEdit: true, hits: 12, score: 72, ...over,
});
export const promptDetail = (over: Partial<PromptDetail> = {}): PromptDetail => {
  const { score: _, ...row } = prompt();
  return { ...row, required: [], defaultPrompt: null, review: null, rangeDays: 30, features: [], totals: totals({ costUsd: 1.5, calls: 8 }), usage: days(), ...over };
};
