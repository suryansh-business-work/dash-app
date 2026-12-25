/** Pieces every HR page shares: who may act, loading and error states, filters. */
import { canManage, Loading, Problem, usePortal, type FormOption, MoreFields } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TablePagination from '@mui/material/TablePagination';
import TextField from '@mui/material/TextField';
import type { ReactNode } from 'react';
import { text, type Rec } from './api.ts';

export { Loading };

/** HR managers (organization owners and admins) act; members only see that the desk is not theirs. */
export function useHr() {
  const { session, org } = usePortal();
  return { org: org.slug, canAct: canManage(session, org), me: session.user.email };
}

/** The no-access note a member gets instead of an HR page. */
export function NoAccess() {
  return <Alert severity="info">Only HR managers can open this. Ask an organization admin if you need access.</Alert>;
}

/** A load that failed (the kit's `Problem`), with a way to try again. */
export function LoadError({ error, onRetry }: Readonly<{ error: Error; onRetry?: () => void }>) {
  return <Problem error={error} retry={onRetry} />;
}

type ApiState<T> = { data: T | null; error: Error | null; loading: boolean; reload: () => void };

/** Loading, error or the page for an API state. A failed reload shows the error, not the stale page. */
export function Loaded<T>({ state, children }: Readonly<{ state: ApiState<T>; children: (data: T) => ReactNode }>) {
  if (state.error) return <LoadError error={state.error} onRetry={state.reload} />;
  if (state.data) return <>{children(state.data)}</>;
  return <Loading />;
}

export { useParam } from '@dashapp/platform-ui';

/** Names as choices. */
export const asChoices = (names: readonly string[]): FormOption[] => names.map((value) => ({ value, label: value }));

type ChoiceProps = Readonly<{ label: string; value: string; onChange: (value: string) => void; options: readonly FormOption[]; none?: string }>;

/** A filter of a list: one of a few, or `none` for all of them (when it may be all). */
export function Choice({ label, value, onChange, options, none }: ChoiceProps) {
  return (
    <TextField select label={label} value={value} onChange={(e) => onChange(e.target.value)} size="small" fullWidth slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
      {none && <MenuItem value="">{none}</MenuItem>}
      {options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
}

/** How many records the request lists show at a time. */
export const PAGE_SIZE = 50;

/** Page numbers under a list that does not fit on one page. */
export function Pager({ total, page, onPage }: Readonly<{ total: number; page: number; onPage: (page: number) => void }>) {
  if (total <= PAGE_SIZE) return null;
  return (
    <TablePagination component="div" count={total} page={page - 1} rowsPerPage={PAGE_SIZE} rowsPerPageOptions={[PAGE_SIZE]}
      onPageChange={(_, next) => onPage(next + 1)} />
  );
}

/** "Asha, Ravi and 3 more": the first `max` of a list of names. */
export const someNames = (names: string[], max: number): string =>
  names.length > max ? `${names.slice(0, max).join(', ')} and ${names.length - max} more` : names.join(', ');

/** People as the choices of a form: name and work email. */
export const peopleOptions = (people: Rec[]): FormOption[] => people.map((p) => ({ value: p.id, label: `${text(p, 'name')} (${text(p, 'email')})` }));

/** Two fields side by side on wide screens. */
export function Row({ children }: Readonly<{ children: ReactNode }>) {
  return <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' }, gap: 1.5 }}>{children}</Box>;
}

/** A closed group of fields a form can be saved without. */
export function More({ title, children, open }: Readonly<{ title: string; children: ReactNode; open?: boolean }>) {
  return <MoreFields title={title} defaultExpanded={open}><Stack spacing={2.5}>{children}</Stack></MoreFields>;
}
