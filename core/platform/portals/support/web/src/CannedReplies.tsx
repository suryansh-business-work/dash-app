/**
 * Canned replies: answers the team wrote once. The page keeps them (name, category, words, in use or not), and the
 * picker in the reply box of a ticket and of a chat adds one to what the agent already typed. Nothing is sent by itself.
 */
import {
  DataTable, errorMessage, FormDialog, FormSelect, FormSwitch, FormText, notifyError, SectionHeader, useApi, useChoices, useConfirm, useDebounced, usePortal, useSchemaForm, type DataColumn,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { cannedPath, deleteCanned, saveCanned, type Canned } from './api.ts';
import { Empty, Loading, Problem } from './common.tsx';
import { cannedSchema } from './schemas.ts';

export function CannedReplies({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { label } = useChoices('tickets', 'category');
  const kept = useApi<{ items: Canned[] }>(cannedPath(org.slug));
  const [editing, setEditing] = useState<Canned | 'new' | null>(null);

  const remove = async (reply: Canned) => {
    if (!await confirm({ title: `Delete “${reply.title}”?`, message: 'To only stop offering it, switch it off instead.', destructive: true })) return;
    await deleteCanned(org.slug, reply.id).then(kept.reload, (error: unknown) => notifyError(errorMessage(error)));
  };
  const columns: DataColumn<Canned>[] = [
    { field: 'title', header: 'Name' },
    { field: 'category', header: 'Category', value: (r) => (r.category ? label(r.category) : 'Any') },
    { field: 'body', header: 'Reply' },
    { field: 'active', header: 'In use', type: 'boolean' },
    { field: 'updatedAt', header: 'Changed', type: 'datetime' },
    { field: 'actions', header: 'Actions', type: 'actions', align: 'right', render: (r) => <Button size="small" color="error" onClick={() => void remove(r)}>Delete</Button> },
  ];
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Ready answers to pick from in a ticket or a chat. An agent always reads and sends them."
        actions={<Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New reply</Button>}
      />
      {!kept.data && (kept.error ? <Problem error={kept.error} retry={kept.reload} /> : <Loading />)}
      {kept.data && (
        <DataTable<Canned>
          tableId="support.canned-replies"
          ariaLabel="Canned replies"
          columns={columns}
          rows={kept.data.items}
          getRowId={(r) => r.id}
          rowLabel={(r) => r.title}
          onRowClick={setEditing}
          emptyText="No canned replies yet. Write the answers you send often."
          searchPlaceholder="Name or words"
        />
      )}
      {editing && <CannedDialog reply={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); kept.reload(); }} />}
    </Stack>
  );
}

function CannedDialog({ reply, onClose, onDone }: Readonly<{ reply: Canned | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const categories = useChoices('tickets', 'category');
  const form = useSchemaForm(cannedSchema, {
    defaultValues: { title: reply?.title ?? '', category: reply?.category ?? '', body: reply?.body ?? '', active: reply?.active ?? true },
    onSubmit: async (values) => {
      await saveCanned(org.slug, reply?.id ?? null, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={reply ? 'Edit reply' : 'New reply'} onClose={onClose}>
      <FormText name="title" label="Name" size="small" hint="Only your team sees it." />
      <FormSelect name="category" label="Category" size="small" options={categories.offered(reply?.category ?? '')} none="Any" />
      <FormText name="body" label="Reply" size="small" multiline minRows={4} />
      <FormSwitch name="active" label="In use" hint="Switched off, it stays here but is not offered." />
    </FormDialog>
  );
}

/** The button in a reply box that offers the replies in use; `onPick` gets the words of the chosen one. */
export function CannedPicker({ disabled, onPick }: Readonly<{ disabled: boolean; onPick: (body: string) => void }>) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="small" color="inherit" disabled={disabled} onClick={() => setOpen(true)}>Canned replies</Button>
      {open && <PickDialog onClose={() => setOpen(false)} onPick={(body) => { setOpen(false); onPick(body); }} />}
    </>
  );
}

function PickDialog({ onClose, onPick }: Readonly<{ onClose: () => void; onPick: (body: string) => void }>) {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const found = useApi<{ items: Canned[] }>(cannedPath(org.slug, { q: useDebounced(q), offered: 'true' }));
  const items = found.data?.items ?? [];
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="canned-replies">
      <DialogTitle id="canned-replies">Pick a reply</DialogTitle>
      <DialogContent dividers>
        <TextField label="Search replies" type="search" size="small" fullWidth autoFocus value={q} onChange={(e) => setQ(e.target.value)} />
        {!found.data && (found.error ? <Problem error={found.error} retry={found.reload} /> : <Loading />)}
        {found.data && items.length === 0 && <Empty>{q ? 'No reply matches.' : 'No canned replies yet. Add them on the Canned replies page.'}</Empty>}
        <List dense aria-label="Canned replies">
          {items.map((r) => (
            <ListItem key={r.id} disablePadding>
              <ListItemButton onClick={() => onPick(r.body)}>
                <ListItemText primary={r.title} secondary={r.body} slotProps={{ secondary: { noWrap: true } }} />
              </ListItemButton>
            </ListItem>
          ))}
        </List>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
