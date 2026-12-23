/** What the pages of the Laundry portal share: where calls go, how moments and money are written, and small pieces of a page. */
import {
  canManage, dateTimeText, Empty, errorMessage, formatMoney, FormField, listQuery, Loading, moduleApi, ModuleSection, notifyError, notifySuccess, OpenRow, orgApi, Problem, request, SectionHeader,
  sectionPath, StatusChip, UrlTabs, useApi, useChoices, usePortal, withQuery, type FormOption, type PortalRecord, type RecordPage, type Tone,
} from '@dashapp/platform-ui';
import Close from '@mui/icons-material/Close';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import IconButton from '@mui/material/IconButton';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableContainer from '@mui/material/TableContainer';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type KeyboardEvent, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

/** The organization a page is open in: the portal's API, whether the person runs it, and the address after the section. */
export function useDesk(section: string) {
  const { org, session } = usePortal();
  const navigate = useNavigate();
  const location = useLocation();
  const base = sectionPath(org.slug, section);
  const root = `${orgApi(org.slug)}/laundry/`;
  const query = (filled: Record<string, string>) => new URLSearchParams(Object.entries(filled).filter((pair) => pair[1] !== '')).toString();
  return {
    boss: canManage(session, org),
    api: (path: string, filled: Record<string, string> = {}) => withQuery(root + path, query(filled)),
    /** `/o/acme/orders/o1` gives `['o1']`. */
    parts: location.pathname.slice(base.length).split('/').filter(Boolean),
    search: new URLSearchParams(location.search),
    /** To an address of this section, or of another one. */
    go: (to: string, other = section) => void navigate(sectionPath(org.slug, other) + to),
  };
}

export const send = <T,>(method: 'POST' | 'PUT', path: string, body: unknown = {}): Promise<T> => request<T>(path, { method, body });

/** Runs what a button started, then says how it went. Resolves to whether it worked. */
export const attempt = (work: () => Promise<unknown>, done: string): Promise<boolean> => work().then(
  () => { notifySuccess(done); return true; },
  (error: unknown) => { notifyError(errorMessage(error)); return false; },
);

/** Up to two hundred records of a module, newest first. */
export function useRecords(module: string, filters: Record<string, string> = {}) {
  const { org } = usePortal();
  const path = withQuery(moduleApi(org.slug, module), listQuery({ filters, pageSize: 200, sort: { field: 'createdAt', dir: 'desc' } }));
  const state = useApi<RecordPage>(path);
  return { items: state.data?.items ?? [], reload: state.reload, state };
}

/** Records of a module as choices, by `label`. */
export function useOptions(module: string, filters: Record<string, string> = {}, label = 'name'): FormOption[] {
  return useRecords(module, filters).items.map((r) => ({ value: r.id, label: String(r.values[label]) }));
}

/** The title of a record a `ref` field links to. */
export const refTitle = (r: PortalRecord, field: string): string => r.refs?.[field]?.title ?? String(r.values[field] ?? '');

// ---- Moments, amounts, counts ----

export const moment = (iso: unknown): string => (typeof iso === 'string' && iso ? dateTimeText(new Date(iso)) : '—');
export const money = (amount: unknown): string => formatMoney(Number(amount ?? 0));
export const pieces = (n: number): string => (n === 1 ? '1 piece' : `${n} pieces`);
/** `2026-12-24T18:30`, as a date and time input holds a moment in the browser's zone. */
export function local(iso: string | undefined): string {
  if (!iso) return '';
  const at = new Date(iso);
  return new Date(at.getTime() - at.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}
/** Today in the browser's zone, `YYYY-MM-DD`. */
export const today = (): string => local(new Date().toISOString()).slice(0, 10);
/** What a date and time input holds, as the server keeps a moment (empty stays empty). */
export const utc = (typed: string): string => (typed ? new Date(typed).toISOString() : '');

// ---- Stages and choices ----

/** How a customer pays. */
export const METHODS = [
  { value: 'cash', label: 'Cash' }, { value: 'upi', label: 'UPI' }, { value: 'card', label: 'Card' }, { value: 'online', label: 'Online' }, { value: 'other', label: 'Other' },
];


/** The stages a load runs on a machine, and the kinds of machine that do each (`plant.rs`). */
export const MACHINES: Readonly<Record<string, readonly string[]>> = { washing: ['washer'], drying: ['dryer'], 'dry-cleaning': ['dry-clean'], ironing: ['press', 'steamer'] };

const TONES: Readonly<Record<string, Tone>> = {
  ready: 'good', delivered: 'good', paid: 'good', done: 'good', settled: 'good', found: 'good', approved: 'good', active: 'good', received: 'info', package: 'info',
  processing: 'info', running: 'info', started: 'info', sent: 'info', out: 'info', booked: 'info', 'picked-up': 'info', planned: 'info',
  rework: 'warn', hold: 'warn', partly: 'warn', unpaid: 'warn', claim: 'warn', open: 'warn', draft: 'warn', 'used-up': 'warn', service: 'warn', transfer: 'warn',
  missing: 'bad', cancelled: 'bad', down: 'bad', short: 'bad', failed: 'bad',
};

/** A record's choice (a stage, a status) as a coloured label, named as the organization names it. */
export function Choice({ module = 'items', field = 'stage', value }: Readonly<{ module?: string; field?: string; value: unknown }>) {
  const { label } = useChoices(module, field);
  const v = String(value);
  return <StatusChip label={label(v)} tone={TONES[v]} />;
}

/** The names of a select field's options, and the options themselves. */
export function useLabels(module: string, field: string) {
  const choices = useChoices(module, field);
  return { label: (v: string) => choices.label(v), options: choices.offered() };
}

// ---- Pieces of a page ----

/** A page of a section: its header, then what it shows. */
export const Page = ({ title, description, actions, children }: Readonly<{ title: string; description?: string; actions?: ReactNode; children: ReactNode }>) => (
  <Stack spacing={2}>
    <SectionHeader title={title} description={description} actions={actions} />
    {children}
  </Stack>
);

/** What a load answered, with the states in between. */
export function Loaded<T>({ state, children }: Readonly<{ state: ReturnType<typeof useApi<T>>; children: (data: T) => ReactNode }>) {
  if (state.error) return <Problem error={state.error} retry={state.reload} />;
  if (!state.data) return <Loading />;
  return children(state.data);
}

/** Fields next to each other where there is room. */
export function Side({ children, columns = 2 }: Readonly<{ children: ReactNode; columns?: number }>) {
  const wide = `repeat(${columns}, minmax(0, 1fr))`;
  return <Box sx={{ display: 'grid', gap: 2, alignItems: 'start', gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: wide } }}>{children}</Box>;
}

export type Column<T> = { label: string; cell: (row: T) => ReactNode; end?: boolean };

/** A table of rows, each opening something when `onOpen` is given; `empty` stands there while there are none. */
export function Rows<T>({ label, columns, rows, empty, onOpen, id }: Readonly<{
  label: string; columns: Column<T>[]; rows: T[]; empty: string; onOpen?: (row: T) => void; id: (row: T) => string;
}>) {
  if (rows.length === 0) return <Empty>{empty}</Empty>;
  const align = (c: Column<T>) => (c.end ? 'right' : 'left');
  return (
    <TableContainer>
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
    </TableContainer>
  );
}

/** Which branch a page shows, outside a form; empty is every branch. */
export function BranchFilter({ value, onChange }: Readonly<{ value: string; onChange: (branch: string) => void }>) {
  const branches = useOptions('branches');
  return (
    <TextField select size="small" label="Branch" value={value} onChange={(e) => onChange(e.target.value)} sx={{ minWidth: 200 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
      <MenuItem value="">Every branch</MenuItem>
      {branches.map((b) => <MenuItem key={b.value} value={b.value}>{b.label}</MenuItem>)}
    </TextField>
  );
}

/** The portal's own page on one tab, and the module's records (to add, change and remove them) on the other. */
export function WithList({ module, work, list, children }: Readonly<{ module: string; work: string; list: string; children: ReactNode }>) {
  const found = usePortal().definition.modules.find((m) => m.id === module)!;
  return <UrlTabs label={list} items={[{ value: 'work', label: work, content: children }, { value: 'list', label: list, content: <ModuleSection module={found} title={list} /> }]} />;
}

// ---- Tags ----

/** A tag as the server keeps it: capitals, no spaces. */
export const cleanTag = (typed: string): string => typed.replace(/\s+/g, '').toUpperCase();

/**
 * The input of a scanner. A barcode scanner types the tag and presses Enter, which hands it over (and does not send a
 * form around it) and empties the field for the next one; people can type a tag and press the button.
 */
export function TagInput({ label = 'Tag', button = 'Add', onTag }: Readonly<{ label?: string; button?: string; onTag: (tag: string) => void }>) {
  const [text, setText] = useState('');
  const hand = () => {
    const tag = cleanTag(text);
    setText('');
    if (tag) onTag(tag);
  };
  const enter = (event: KeyboardEvent) => {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    hand();
  };
  return (
    <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
      <TextField
        size="small" label={label} value={text} onChange={(e) => setText(e.target.value)} onKeyDown={enter} autoComplete="off" sx={{ flex: 1 }}
        slotProps={{ htmlInput: { spellCheck: false, autoCapitalize: 'characters' } }}
      />
      <Button variant="outlined" color="inherit" onClick={hand}>{button}</Button>
    </Stack>
  );
}

/**
 * The tags of a form field (`tags`), scanned one by one, each with a button that takes it out again, and the field's
 * message under them.
 */
export function TagsField({ name = 'tags', label }: Readonly<{ name?: string; label: string }>) {
  return (
    <FormField<string[]> name={name}>
      {({ value, onChange, error }) => (
        <Stack spacing={1}>
          <TagInput label={label} onTag={(tag) => { if (!value.includes(tag)) onChange([...value, tag]); }} />
          {value.length === 0
            ? <Typography variant="body2" color="text.secondary">Nothing scanned yet.</Typography>
            : (
              <Stack component="ul" aria-label="Scanned" sx={{ listStyle: 'none', m: 0, p: 0, gap: 0.5 }}>
                {value.map((tag) => (
                  <Stack component="li" key={tag} direction="row" sx={{ alignItems: 'center', gap: 1 }}>
                    <Typography variant="body2" sx={{ fontFamily: 'monospace', fontWeight: 600, flex: 1 }}>{tag}</Typography>
                    <IconButton size="small" aria-label={`Take ${tag} out`} onClick={() => onChange(value.filter((t) => t !== tag))}><Close fontSize="small" /></IconButton>
                  </Stack>
                ))}
              </Stack>
            )}
          {error && <FormHelperText error>{error}</FormHelperText>}
        </Stack>
      )}
    </FormField>
  );
}
