/** Words and small pieces the people pages share: roles, statuses, and what moved. */
import { ScrollBox, StatusChip, usePortal, type Module, type Tone } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, type ReactNode } from 'react';
import { LEVELS, type Move, type Person, type PersonStatus } from './api.ts';

export const nameOf = (p: Pick<Person, 'name' | 'email'>) => p.name || p.email;

export const ROLE: Record<string, string> = { owner: 'Owner', admin: 'Admin', member: 'Member' };
export const roleLabel = (role: string) => ROLE[role] ?? role;
/** Nothing for someone who never had a role. */
export function RoleChip({ role }: Readonly<{ role: string }>) {
  return role && <StatusChip label={roleLabel(role)} tone={role === 'member' ? 'neutral' : 'info'} />;
}

type Look = { label: string; tone: Tone };
export const STATUS: Record<PersonStatus, Look> = {
  active: { label: 'Active', tone: 'good' },
  invited: { label: 'Invited', tone: 'info' },
  suspended: { label: 'Suspended', tone: 'bad' },
  left: { label: 'Left', tone: 'neutral' },
};
export function PersonChip({ status }: Readonly<{ status: PersonStatus }>) {
  return <StatusChip {...STATUS[status]} />;
}

export const ACTION: Record<string, string> = {
  profile: 'Details', roles: 'Custom roles', places: 'Places', invite: 'Invite', access: 'Access', remove: 'Remove', suspend: 'Suspend', restore: 'Restore',
};
/** How far a change of access is, for the changes and the history alike. */
const STEP: Record<string, Look> = {
  waiting: { label: 'Waiting', tone: 'warn' },
  asked: { label: 'Asked', tone: 'warn' },
  saved: { label: 'Saved', tone: 'good' },
  done: { label: 'Done', tone: 'good' },
  refused: { label: 'Refused', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
};
export function StepChip({ step }: Readonly<{ step: string }>) {
  return <StatusChip {...(STEP[step] ?? { label: step, tone: 'neutral' })} />;
}

/** What is missing or wrong in someone's details. */
const ISSUES: Record<string, string> = {
  'no-name': 'No name', 'no-phone': 'No phone', 'bad-phone': 'Phone looks wrong', 'same-phone': 'Same phone as someone else', 'no-portal': 'Opens no portal',
};
export const issueText = (issues: readonly string[] = []) => issues.map((i) => ISSUES[i] ?? i).join(', ');

/** The organization's own definition of a module. */
export function useModule(id: string): Module {
  const { definition } = usePortal();
  return definition.modules.find((m) => m.id === id)!;
}

/** Portal ids as the names people know. */
export function usePortalNames(): (ids: readonly string[]) => string {
  const { session } = usePortal();
  const names = useMemo(() => new Map(session.apps.map((a) => [a.id, a.name])), [session.apps]);
  return useCallback((ids) => ids.map((id) => names.get(id) ?? id).join(', '), [names]);
}

/** What someone with this role and these portals opens, in words. */
export function useOpens(): (role: string, portals: readonly string[]) => string {
  const names = usePortalNames();
  return useCallback((role, portals) => (role === 'owner' || role === 'admin' ? 'Every portal' : names(portals) || 'No portal'), [names]);
}

const OWN: Record<string, string> = { role: 'Role', portals: 'Portals' };

/** "Phone: 98 → 99", one line per value that moved; a private one only says that it changed. */
export function Moves({ moves }: Readonly<{ moves: readonly Move[] }>) {
  const { fields } = useModule('member-profiles');
  const names = usePortalNames();
  const label = (key: string) => OWN[key] ?? fields.find((f) => f.key === key)?.label ?? key;
  const shown = (field: string, value: string | null | undefined) => {
    if (!value) return 'empty';
    if (field === 'portals') return names(value.split(', '));
    return field === 'role' ? roleLabel(value) : value;
  };
  return <MoveLines moves={moves} label={label} shown={shown} />;
}

/** What moved of a custom role: its details, and its level in each portal (`portal:<id>`). */
export function RoleMoves({ moves }: Readonly<{ moves: readonly Move[] }>) {
  const { fields } = useModule('roles');
  const names = usePortalNames();
  const portalOf = (key: string) => (key.startsWith('portal:') ? key.slice(7) : null);
  const label = (key: string) => {
    const portal = portalOf(key);
    return portal ? names([portal]) : fields.find((f) => f.key === key)!.label;
  };
  const shown = (field: string, value: string | null | undefined) => {
    if (portalOf(field)) return LEVELS.find((l) => l.value === (value ?? 'none'))!.label;
    const option = fields.find((f) => f.key === field)!.options?.find((o) => o.value === value);
    return option ? option.label : value || 'empty';
  };
  return <MoveLines moves={moves} label={label} shown={shown} />;
}

function MoveLines({ moves, label, shown }: Readonly<{ moves: readonly Move[]; label: (field: string) => string; shown: (field: string, value: string | null | undefined) => string }>) {
  return (
    <Stack>
      {moves.map((m) => (
        <Typography key={m.field} variant="body2" sx={{ overflowWrap: 'anywhere' }}>
          {m.private ? `${label(m.field)} changed (private)` : `${label(m.field)}: ${shown(m.field, m.before)} → ${shown(m.field, m.after)}`}
        </Typography>
      ))}
    </Stack>
  );
}

/** A small table of lines that came with a page: no paging, no sorting. */
export function Lines({ label, heads, rows }: Readonly<{ label: string; heads: string[]; rows: Array<{ id: string; cells: ReactNode[] }> }>) {
  return (
    <ScrollBox label={label}>
      <Table size="small" aria-label={label}>
        <TableHead>
          <TableRow>{heads.map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow>
        </TableHead>
        <TableBody>
          {rows.map((r) => <TableRow key={r.id}>{r.cells.map((cell, i) => <TableCell key={heads[i]}>{cell}</TableCell>)}</TableRow>)}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}
