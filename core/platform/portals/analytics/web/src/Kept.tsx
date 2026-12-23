import { Card, errorMessage, notifyError, notifySuccess, request, useApi, useConfirm, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import type { ReactNode } from 'react';
import { useState } from 'react';
import { analyticsApi } from './api.ts';
import { ReasonDialog } from './Reason.tsx';

export type KeptPage<T> = { total: number; page: number; pageSize: number; items: T[] };

/**
 * Something private that is kept and watched only with a reason (replays, screen recordings): its pages, the one that is
 * open, the question why, and deleting.
 */
export function useKept<T extends { id: string }, W, P extends KeptPage<T> = KeptPage<T>>(base: string, noun: string) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [page, setPage] = useState(1);
  const [asking, setAsking] = useState<T | null>(null);
  const [open, setOpen] = useState<W | null>(null);
  const state = useApi<P>(`${analyticsApi(org.slug, base)}?page=${page}`);
  const path = (id: string) => analyticsApi(org.slug, `${base}/${encodeURIComponent(id)}`);
  const watch = async (reason: string) => {
    setOpen(await request<W>(`${path(asking!.id)}/watch`, { method: 'POST', body: { reason } }));
    setAsking(null);
  };
  const remove = async (row: T) => {
    if (!(await confirm({ title: `Delete this ${noun}?`, confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await request(path(row.id), { method: 'DELETE' });
      notifySuccess(`The ${noun} is deleted.`);
      setOpen(null);
      state.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  const dialog = asking && <ReasonDialog title={`Watch this ${noun}`} onReason={watch} onClose={() => setAsking(null)} />;
  return { state, open, setOpen, setAsking, remove, dialog, page: (d: P) => <Pages kept={d} onPage={setPage} /> };
}

function Pages<T>({ kept, onPage }: Readonly<{ kept: KeptPage<T>; onPage: (page: number) => void }>) {
  return kept.total > kept.pageSize ? <Pagination sx={{ mt: 1 }} page={kept.page} count={Math.ceil(kept.total / kept.pageSize)} onChange={(_, p) => onPage(p)} /> : null;
}

/** The one that is open, with its delete and close. */
export function OpenCard({ title, onDelete, onClose, children }: Readonly<{ title: string; onDelete: () => void; onClose: () => void; children: ReactNode }>) {
  return (
    <Card title={title} action={<Stack direction="row" spacing={1}><Button color="error" onClick={onDelete}>Delete</Button><Button color="inherit" onClick={onClose}>Close</Button></Stack>}>
      {children}
    </Card>
  );
}

/** The button that asks why before opening one row. */
export function WatchButton({ label, onClick }: Readonly<{ label: string; onClick: () => void }>) {
  return <Button sx={{ minHeight: 44 }} aria-label={label} onClick={onClick}>Watch</Button>;
}
