/**
 * How a table searches, chosen by each person (kept in this browser with the table's other choices): how long it waits
 * after the last key, whether it searches while typing or only on Enter (or the search button), and whether a sentence
 * is turned into the table's filters by the AI (`POST /api/o/:org/search/filters`, engine `search/filters.rs`).
 */
import { orgApi, request } from '../api.ts';
import { columnType, isFilterableColumn, type ColumnFilter, type DataColumn } from './model.ts';

export type SearchMode = 'typing' | 'enter';
export type TableSearchSettings = { wait: number; mode: SearchMode; ai: boolean };

/** The waits a person can choose, in milliseconds. */
export const SEARCH_WAITS = [200, 300, 500, 800, 1000, 1500, 2000, 3000, 5000] as const;
export const DEFAULT_SEARCH: TableSearchSettings = { wait: 300, mode: 'typing', ai: false };

/** Settings read back from the browser: anything unknown or out of range becomes the default. */
export function searchSettingsOf(raw: unknown): TableSearchSettings {
  const given = (raw !== null && typeof raw === 'object' ? raw : {}) as Record<string, unknown>;
  const wait = SEARCH_WAITS.find((w) => w === given.wait) ?? DEFAULT_SEARCH.wait;
  return { wait, mode: given.mode === 'enter' ? 'enter' : 'typing', ai: given.ai === true };
}

/** What the AI read in a sentence: the words left to search, the filters and one line saying what is shown. */
export type AiReading = { search: string; filters: ColumnFilter[]; summary: string };

/** Asks the AI to turn `text` into filters of the columns a person may filter. */
export function readSentence<T>(org: string, table: string, text: string, columns: readonly DataColumn<T>[]): Promise<AiReading> {
  const described = columns.filter(isFilterableColumn).map((c) => ({ field: c.field, label: c.header, type: columnType(c), options: c.options ?? [] }));
  return request<AiReading>(`${orgApi(org)}/search/filters`, { method: 'POST', body: { table, text, columns: described } });
}

/** The filters the AI read replace the ones of the same columns; the others stay. */
export const mergeFilters = (current: readonly ColumnFilter[], read: readonly ColumnFilter[]): ColumnFilter[] =>
  [...current.filter((f) => !read.some((r) => r.field === f.field)), ...read];
