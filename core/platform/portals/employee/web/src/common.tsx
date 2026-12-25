/** Pieces every Employee page shares: loading and error states, the "no record yet" state, labels and balances. */
import { errorMessage, notifyError, ScrollBox, StatusChip, type Tone, MoreFields } from '@dashapp/platform-ui';
import Paper from '@mui/material/Paper';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import type { Balance } from './api.ts';

// Loading, error and empty states are the shared kit's; re-exported so the pages keep importing them from here.
import { Empty, Loading, Problem } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';

export { Empty, Loading, Problem };

type State<T> = { data: T | null; error: Error | null; reload: () => void };

/** Loading, the error with a retry, or the page; while it loads again the last page stays. */
export function Loaded<T>({ state, children }: Readonly<{ state: State<T>; children: (data: T) => ReactNode }>) {
  if (state.data) return <>{children(state.data)}</>;
  return state.error ? <Problem error={state.error} retry={state.reload} /> : <Loading />;
}

/** What someone wrote, with its lines and an optional label above; nothing when it is empty. */
export function Said({ label, children }: Readonly<{ label?: string; children: unknown }>) {
  if (typeof children !== 'string' || !children.trim()) return null;
  return (
    <div>
      {label && <Typography variant="caption" color="text.secondary" component="div">{label}</Typography>}
      <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{children}</Typography>
    </div>
  );
}

/** Does something at once; what goes wrong is a message. True when it worked. */
export async function tried(work: () => Promise<unknown>): Promise<boolean> {
  try {
    await work();
    return true;
  } catch (error) {
    notifyError(errorMessage(error));
    return false;
  }
}

/** Shown until HR has put the signed-in person on record. */
export function NoRecord() {
  return (
    <Paper variant="outlined" sx={{ p: 3, textAlign: 'center' }}>
      <Typography variant="h2" component="h2" gutterBottom>HR has not added your record yet</Typography>
      <Typography variant="body2" color="text.secondary">
        Once HR adds you as an employee, your job details, leave, payslips and bank account appear here.
      </Typography>
    </Paper>
  );
}

export const HALF_DAYS: Record<string, string> = { 'first-half': 'First half', 'second-half': 'Second half' };

const STATUS: Record<string, { label: string; tone: Tone }> = {
  pending: { label: 'Pending', tone: 'warn' },
  approved: { label: 'Approved', tone: 'good' },
  rejected: { label: 'Declined', tone: 'bad' },
  declined: { label: 'Declined', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
  withdrawn: { label: 'Withdrawn', tone: 'neutral' },
  submitted: { label: 'Submitted', tone: 'info' },
  paid: { label: 'Paid', tone: 'good' },
  waiting: { label: 'To be paid', tone: 'neutral' },
  held: { label: 'On hold', tone: 'warn' },
  processing: { label: 'Being paid', tone: 'info' },
  failed: { label: 'Payment failed', tone: 'bad' },
  assigned: { label: 'Assigned', tone: 'warn' },
  reviewed: { label: 'Reviewed', tone: 'good' },
  missed: { label: 'Missed', tone: 'bad' },
  active: { label: 'Active', tone: 'info' },
  completed: { label: 'Completed', tone: 'good' },
  'not-started': { label: 'Self-assessment open', tone: 'warn' },
  'self-review': { label: 'Self-assessment open', tone: 'warn' },
  'manager-review': { label: 'With the manager', tone: 'info' },
  'in-progress': { label: 'In progress', tone: 'info' },
  open: { label: 'Open', tone: 'warn' },
  done: { label: 'Done', tone: 'good' },
  resolved: { label: 'Resolved', tone: 'good' },
  closed: { label: 'Closed', tone: 'neutral' },
  sent: { label: 'To sign', tone: 'warn' },
  opened: { label: 'To sign', tone: 'warn' },
  signed: { label: 'Signed', tone: 'good' },
  'to-read': { label: 'To read', tone: 'info' },
  expired: { label: 'Too late', tone: 'bad' },
};

export function Status({ value, rejected = 'Declined' }: Readonly<{ value: unknown; rejected?: string }>) {
  const s = typeof value === 'string' ? STATUS[value] : undefined;
  if (!s) return <StatusChip label={typeof value === 'string' ? value : '—'} />;
  return <StatusChip label={value === 'rejected' ? rejected : s.label} tone={s.tone} />;
}

/** "1.5 days", "1 day". */
export const daysText = (n: number | null | undefined): string => (n === null || n === undefined ? '—' : `${n} ${n === 1 ? 'day' : 'days'}`);

/** Leave balances for the year: available (or "Unpaid"), granted, carried, adjusted, taken, pending. */
export function BalanceTable({ balances }: Readonly<{ balances: Balance[] }>) {
  if (balances.length === 0) return <Empty>HR has not set up leave types yet.</Empty>;
  return (
    <ScrollBox label="Leave balances">
      <Table size="small" aria-label="Leave balances">
        <TableHead>
          <TableRow>
            <TableCell>Leave type</TableCell>
            <TableCell align="right">Available</TableCell>
            <TableCell align="right">Granted</TableCell>
            <TableCell align="right">Carried over</TableCell>
            <TableCell align="right">Adjusted</TableCell>
            <TableCell align="right">Taken</TableCell>
            <TableCell align="right">Waiting</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {balances.map((b) => (
            <TableRow key={b.code}>
              <TableCell>{b.name}</TableCell>
              <TableCell align="right">{b.available === null ? 'Unpaid' : b.available}</TableCell>
              <TableCell align="right">{b.granted}</TableCell>
              <TableCell align="right">{b.carried}</TableCell>
              <TableCell align="right">{b.adjusted}</TableCell>
              <TableCell align="right">{b.taken}</TableCell>
              <TableCell align="right">{b.pending}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

/** A closed group of fields a form can be saved without. */
export function More({ title, children, open }: Readonly<{ title: string; children: ReactNode; open?: boolean }>) {
  return <MoreFields title={title} defaultExpanded={open}><Stack spacing={2.5}>{children}</Stack></MoreFields>;
}
