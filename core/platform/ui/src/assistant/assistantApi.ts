/** The assistant of the AI portal, asked from the header of any other portal with the person's own sign-in (README "The assistant in every portal"). */
import { toApiError, type RequestOptions } from '../api.ts';
import { appUrl } from '../shell/AppLauncher.tsx';
import { keywords, pickSources, searchAll, sourceOf, type Row } from '../search/searchApi.ts';
import type { Session, SessionApp, SessionOrg } from '../types.ts';

export const AI_PORTAL = 'ai';

export type AssistantStart = { name: string; greeting: string; shut: string | null };
export type AssistantAction = {
  id: string; message: string; label: string; summary: string; details: Array<{ label: string; value: string }>; status: string; result: string;
};
export type AssistantMessage = { id: string; status: string; question: string; answer: string; doubt: string; sources: Array<{ id: string; title: string }> };
export type AssistantChat = { messages: AssistantMessage[]; actions: AssistantAction[] };

/** The AI portal, when this person may open it here; null in the AI portal itself, which has the whole page. */
export function assistantApp(session: Session, org: SessionOrg): SessionApp | null {
  if (session.portal.id === AI_PORTAL || !org.portals.includes(AI_PORTAL)) return null;
  return session.apps.find((app) => app.id === AI_PORTAL) ?? null;
}

/** One request to the assistant's routes; it fails with the same `ApiError` as `request`, and never leaves this page to sign in. */
export async function callAssistant<T>(app: SessionApp, org: SessionOrg, part: string, options: RequestOptions = {}): Promise<T> {
  const writes = options.method === 'POST';
  const response = await fetch(`${app.url.replace(/\/+$/, '')}/api/o/${encodeURIComponent(org.slug)}/assistant/${part}`, {
    method: options.method ?? 'GET',
    credentials: 'include',
    headers: { accept: 'application/json', ...(writes && { 'x-portal-request': '1', 'content-type': 'application/json' }) },
    body: writes ? JSON.stringify(options.body ?? {}) : undefined,
    signal: options.signal,
  });
  const body: unknown = await response.json().catch(() => null);
  if (!response.ok) throw toApiError(response.status, body);
  return body as T;
}

/** The records of every portal that hold words of the question, as this person may see them. */
export async function recordsFor(session: Session, org: SessionOrg, question: string, signal: AbortSignal): Promise<Row[]> {
  const words = keywords(question).join(' ');
  if (!words) return [];
  const states = await searchAll(session.apps, org, session.portal.id, words, { mode: 'any', limit: 8 }, signal, () => undefined);
  return pickSources(states, org, session.portal.id);
}

export function askAssistant(app: SessionApp, org: SessionOrg, question: string, chat: string | null, page: string, rows: readonly Row[]): Promise<{ chat: string }> {
  return callAssistant(app, org, 'questions', { method: 'POST', body: { question, chat: chat ?? '', page, records: rows.map(sourceOf) } });
}

/** A page of the AI portal in this organization. */
export const assistantPage = (app: SessionApp, org: SessionOrg, tail: string) => `${appUrl(app, org)}/${tail}`;
