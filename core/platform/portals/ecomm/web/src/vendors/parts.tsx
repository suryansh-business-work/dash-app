/** What the seller pages of the shop share: status names, tabs by status, a window that shows one record, and the way to say a decision. */
import { formatDateTime, request, StatusChip, type ConfirmOptions } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { toneOf } from '../labels.ts';
import { act, Timeline } from '../common.tsx';
import type { Seller } from './types.ts';

export const SELLER_STATUS: Record<string, string> = {
  draft: 'Not sent yet', pending: 'Waiting for the shop', changes: 'Changes asked for', approved: 'Approved', rejected: 'Turned down', suspended: 'Paused', removed: 'Removed',
};
export const REQUEST_STATUS: Record<string, string> = { pending: 'Waiting', changes: 'Changes asked for', approved: 'Approved', rejected: 'Turned down', withdrawn: 'Taken back' };
export const PLACE_STATUS: Record<string, string> = { pending: 'Waiting', changes: 'Changes asked for', approved: 'Approved', rejected: 'Turned down' };
export const REMOVAL_STATUS: Record<string, string> = { requested: 'Asked for', notice: 'In the notice time', done: 'Done', rejected: 'Turned down', cancelled: 'Cancelled' };
export const LINK_STATUS: Record<string, string> = { none: 'Not set', review: 'Waiting for the shop', approved: 'Approved', rejected: 'Turned down', disconnected: 'Disconnected' };

export const label = (names: Record<string, string>, value: string) => <StatusChip label={names[value] ?? value} tone={toneOf(value)} />;
export const when = (value: string | null) => (value ? formatDateTime(value) : null);
/** Asks first; when the answer is yes, does it and says how it went. Resolves to whether it was done. */
export async function sure(confirm: (options: ConfirmOptions) => Promise<boolean>, options: ConfirmOptions, work: () => Promise<unknown>, done: string): Promise<boolean> {
  return (await confirm(options)) && act(work, done);
}
export const send = (path: string, body: unknown, method: 'POST' | 'PUT' | 'DELETE' = 'POST') => request(path, { method, body });

/** A tab for everything and one for every status; `children` draws the list of one. */
export function StatusTabs({ name, statuses, children }: Readonly<{ name: string; statuses: Record<string, string>; children: (status: string) => ReactNode }>) {
  const [status, setStatus] = useState('');
  return (
    <Stack spacing={1.5}>
      <Tabs value={status} onChange={(_, next: string) => setStatus(next)} variant="scrollable" scrollButtons="auto" aria-label={name} sx={{ borderBottom: 1, borderColor: 'divider' }}>
        <Tab value="" label="All" />
        {Object.entries(statuses).map(([value, text]) => <Tab key={value} value={value} label={text} />)}
      </Tabs>
      {children(status)}
    </Stack>
  );
}

/** A window that shows one record, with what can be done to it. */
export function View({ title, actions, onClose, children }: Readonly<{ title: string; actions?: ReactNode; onClose: () => void; children: ReactNode }>) {
  return (
    <Dialog open fullWidth maxWidth="md" onClose={onClose} aria-label={title}>
      <DialogTitle>{title}</DialogTitle>
      <DialogContent><Stack spacing={2} sx={{ pt: 0.5 }}>{children}</Stack></DialogContent>
      <DialogActions sx={{ flexWrap: 'wrap', gap: 1 }}>
        {actions}
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
    </Dialog>
  );
}

export function Heading({ children }: Readonly<{ children: ReactNode }>) {
  return <Typography variant="h3" component="h3" sx={{ fontSize: '1rem', fontWeight: 600 }}>{children}</Typography>;
}

/** What happened to a seller, as the timeline of an order shows it. */
export function History({ seller }: Readonly<{ seller: Seller }>) {
  return <Timeline events={seller.history.toReversed().map((e) => ({ at: e.at, kind: e.kind, text: e.text, note: '', by: e.by }))} />;
}
