import { t } from '../i18n/texts.ts';
import type { SessionOrg } from '../types.ts';
import { portalRows, rowsOf, type PortalState, type Row } from './searchApi.ts';

/** A heading and the rows under it; `more` is how many were left out. */
export type Group = { id: string; title: string; rows: Row[]; more: number };

/**
 * The results as the palette shows them: first where to go (pages of every portal and the portals themselves), then the
 * records of each portal, the open portal first and then the one with the best result.
 */
export function groupsOf(states: readonly PortalState[], org: SessionOrg, apps: Parameters<typeof portalRows>[0], currentId: string, query: string, perPortal = 5, pagesMax = 6): Group[] {
  const all = states.map((state) => ({ state, rows: rowsOf(state, org, currentId) }));
  const bias = (row: Row) => row.score + (row.portalId === currentId ? 10 : 0);
  const places = [...all.flatMap((a) => a.rows.filter((r) => r.kind === 'page')), ...portalRows(apps, org, currentId, query)].sort((a, b) => bias(b) - bias(a));
  const groups: Group[] = [];
  if (places.length > 0) groups.push({ id: 'places', title: t('Go to'), rows: places.slice(0, pagesMax), more: Math.max(0, places.length - pagesMax) });
  const found = all
    .map(({ state, rows }) => ({ app: state.app, rows: rows.filter((r) => r.kind === 'record').sort((a, b) => b.score - a.score) }))
    .filter((g) => g.rows.length > 0)
    .sort((a, b) => (a.app.id === currentId ? -1 : b.app.id === currentId ? 1 : b.rows[0]!.score - a.rows[0]!.score));
  for (const { app, rows } of found) {
    groups.push({ id: app.id, title: t('{{portal}} records', { portal: app.name }), rows: rows.slice(0, perPortal), more: Math.max(0, rows.length - perPortal) });
  }
  return groups;
}

/** Splits `text` at the words, so the places they stand can be marked. */
export function marked(text: string, words: readonly string[]): Array<{ text: string; hit: boolean }> {
  const escaped = words.filter(Boolean).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  if (escaped.length === 0 || !text) return [{ text, hit: false }];
  const parts = text.split(new RegExp(`(${escaped.join('|')})`, 'i'));
  return parts.filter((p) => p !== '').map((p) => ({ text: p, hit: escaped.length > 0 && new RegExp(`^(?:${escaped.join('|')})$`, 'i').test(p) }));
}

const RECENT_KEY = 'dashapp.search.recent';
const RECENT_MAX = 6;

/** The words this person searched for lately, in this browser. */
export function recentSearches(): string[] {
  try {
    const value: unknown = JSON.parse(window.localStorage.getItem(RECENT_KEY) ?? '[]');
    return Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string').slice(0, RECENT_MAX) : [];
  } catch {
    return [];
  }
}

export function rememberSearch(query: string): void {
  const text = query.trim();
  if (text.length < 2) return;
  try {
    window.localStorage.setItem(RECENT_KEY, JSON.stringify([text, ...recentSearches().filter((r) => r !== text)].slice(0, RECENT_MAX)));
  } catch {
    // Private mode or a full quota: nothing is remembered.
  }
}

export function forgetSearches(): void {
  try {
    window.localStorage.removeItem(RECENT_KEY);
  } catch {
    // Nothing was kept.
  }
}
