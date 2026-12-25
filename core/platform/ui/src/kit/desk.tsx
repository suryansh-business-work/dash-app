/** What the own pages of a portal share: where calls go, whether the person runs the organization, records to choose from, and tables that open something. */
import MenuItem from '@mui/material/MenuItem';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import { useEffect, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { listQuery, moduleApi, orgApi, request, useApi, withQuery } from '../api.ts';
import { canManage, sectionPath, usePortal } from '../context.ts';
import { onRecordsChanged } from '../engine/happened.ts';
import type { FormOption } from '../forms/FormFields.tsx';
import { dateTimeText } from '../i18n/formats.ts';
import { ADD, addableList, useAdd } from '../records/addable.tsx';
import { useChoices } from '../setup.ts';
import type { PortalRecord, RecordPage } from '../types.ts';
import { Empty, StatusChip, type Tone } from './display.tsx';
import { OpenRow } from './OpenRow.tsx';
import { ScrollBox } from './ScrollBox.tsx';

type Query = Record<string, string>;

/** The organization a page is open in: the portal's own API (`/api/o/acme/<portal>/…`), whether the person runs it, and the address after the section. */
export function useDesk(section: string) {
  const { definition, org, session } = usePortal();
  const navigate = useNavigate();
  const { pathname, search } = useLocation();
  const home = sectionPath(org.slug, section);
  return {
    org: org.slug,
    boss: canManage(session, org),
    api: (path: string, query: Query = {}) => withQuery(`${orgApi(org.slug)}/${definition.id}/${path}`, new URLSearchParams(Object.entries(query).filter(([, v]) => v !== '')).toString()),
    /** `/o/acme/bookings/b1` gives `['b1']`. */
    parts: pathname.slice(home.length).split('/').filter(Boolean),
    query: new URLSearchParams(search),
    go: (to: string) => void navigate(`${home}${to}`),
    open: (other: string, to = '') => void navigate(`${sectionPath(org.slug, other)}${to}`),
  };
}

export const send = <T,>(method: 'POST' | 'PUT', path: string, body: unknown = {}): Promise<T> => request<T>(path, { method, body });

/** Records of a module as choices, named by `label`. */
export function useOptions(module: string, label = 'name', filters: Query = {}): FormOption[] {
  const { org } = usePortal();
  const { data, reload } = useApi<RecordPage>(withQuery(moduleApi(org.slug, module), listQuery({ filters, pageSize: 100 })));
  useEffect(() => onRecordsChanged(module, reload), [module, reload]);
  return addableList((data?.items ?? []).map((r) => ({ value: r.id, label: String(r.values[label]) })), module, filters);
}

/** Up to a hundred records of a module, newest first. */
export function useRecords(module: string, field = 'createdAt') {
  const { org } = usePortal();
  const state = useApi<RecordPage>(withQuery(moduleApi(org.slug, module), listQuery({ pageSize: 100, sort: { field, dir: 'desc' } })));
  return { items: state.data?.items ?? [], reload: state.reload };
}

/** The title of a record a `ref` field links to. */
export const refTitle = (r: Pick<PortalRecord, 'refs'>, field: string): string => r.refs?.[field]?.title ?? '';

/** A record's choice (a status) as a coloured label, named as the organization names it. */
export function RecordChoice({ module, field = 'status', value, tones }: Readonly<{ module: string; field?: string; value: unknown; tones: Readonly<Record<string, Tone>> }>) {
  const { label } = useChoices(module, field);
  return <StatusChip label={label(String(value))} tone={tones[String(value)]} />;
}

/** An ISO moment as people here write one. */
export const moment = (iso: string): string => dateTimeText(new Date(iso));

const two = (n: number): string => String(n).padStart(2, '0');
/** The day of a moment in the browser's zone, `YYYY-MM-DD`. */
export const dayOf = (at: Date): string => `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`;
/** `09:05` in the browser's zone. */
export function clock(iso: string): string {
  const at = new Date(iso);
  return `${two(at.getHours())}:${two(at.getMinutes())}`;
}
/** The day `by` days after (or before) a day. */
export function dayAfter(day: string, by: number): string {
  const at = new Date(`${day}T12:00:00`);
  at.setDate(at.getDate() + by);
  return dayOf(at);
}

/** A list to choose one record from, outside a form (which project a page shows). */
export function Picker({ label, value, options, onChange, none }: Readonly<{ label: string; value: string; options: FormOption[]; onChange: (v: string) => void; none?: string }>) {
  const { add, form } = useAdd(options, onChange);
  return (
    <>
      <TextField select size="small" label={label} value={value} onChange={(e) => (e.target.value === ADD ? add!.onClick() : onChange(e.target.value))} sx={{ minWidth: 220 }}>
        {none !== undefined && <MenuItem value="">{none}</MenuItem>}
        {options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
        {add && <MenuItem value={ADD}>{add.label}</MenuItem>}
      </TextField>
      {form}
    </>
  );
}

export type Column<T> = { label: string; cell: (row: T) => ReactNode; end?: boolean };

/** A table of rows, each opening something when `onOpen` is given; `empty` stands there while there are none. */
export function Rows<T>({ label, columns, rows, empty, onOpen, id }: Readonly<{
  label: string; columns: Column<T>[]; rows: T[]; empty: string; onOpen?: (row: T) => void; id: (row: T) => string;
}>) {
  if (rows.length === 0) return <Empty>{empty}</Empty>;
  const align = (c: Column<T>) => (c.end ? 'right' : 'left');
  return (
    <ScrollBox label={label}>
      <Table size="small" aria-label={label}>
        <TableHead><TableRow>{columns.map((c) => <TableCell key={c.label} align={align(c)}>{c.label}</TableCell>)}</TableRow></TableHead>
        <TableBody>
          {rows.map((row) => (
            <OpenRow key={id(row)} onOpen={onOpen && (() => onOpen(row))}>
              {columns.map((c) => <TableCell key={c.label} align={align(c)}>{c.cell(row)}</TableCell>)}
            </OpenRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}
