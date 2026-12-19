import { useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { sectionPath } from '../context.ts';
import type { Field, Kpi, Module, Section } from '../types.ts';
import type { ColumnFilter } from '../table/model.ts';

const FILTERED: ReadonlyArray<Field['type']> = ['select', 'multiselect', 'boolean'];
const canFilter = (field: Field | undefined): field is Field => Boolean(field?.filter) && FILTERED.includes(field!.type);

/** The page that lists the records a number counts, filtered the same way where the list has such a filter; null without one. */
export function listLink(kpi: Kpi, modules: readonly Module[], sections: readonly Section[], org: string): string | null {
  const section = sections.find((s) => s.module === kpi.module);
  if (!section) return null;
  const fields = modules.find((m) => m.id === kpi.module)?.fields;
  const params = new URLSearchParams();
  for (const { field, op, value } of kpi.where ?? []) {
    if (op === 'eq' && canFilter(fields?.find((f) => f.key === field))) params.set(`f.${field}`, String(value));
  }
  const query = params.toString();
  return `${sectionPath(org, section.id)}${query && `?${query}`}`;
}

/** The filters a list opens with: `f.<field>=<value>` in the page's address, for the fields it can filter. */
export function useAddressFilters(module: Module): Record<string, string> {
  const [params] = useSearchParams();
  const [filters] = useState(() => Object.fromEntries(module.fields.filter(canFilter).flatMap((f) => {
    const value = params.get(`f.${f.key}`);
    return value ? [[f.key, value]] : [];
  })));
  return filters;
}

/** The same as the filters of a DataTable. */
export const columnFilters = (module: Module, filters: Record<string, string>): ColumnFilter[] => Object.entries(filters).map(([field, value]) =>
  (module.fields.find((f) => f.key === field)!.type === 'boolean' ? { field, op: value === 'true' ? 'is_true' : 'is_false' } : { field, op: 'in', values: [value] }));
