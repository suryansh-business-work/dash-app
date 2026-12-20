/** What people were asked for and sent, for owners and admins, and asking for more. */
import { FormAutocomplete, FormCheckboxes, FormDate, FormDialog, formatDateTime, FormText, notifySuccess, notifyWarning, OpenRow, ScrollBox, useApi, useDebounced, useParam, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { membersPath, type Person } from '../api.ts';
import { Empty, Loading, Problem, text } from '../common.tsx';
import { nameOf } from '../people.tsx';
import { askPeople, papersPath, settingsPath, type Papers, type Settings } from './api.ts';
import { PaperDialog } from './PaperDialog.tsx';
import { askSchema } from './schemas.ts';
import { PaperStatus } from './words.tsx';

const STATES = { todo: 'Waits for you', waiting: 'Waits for them', done: 'Done' };
const LOOK = { slotProps: { select: { displayEmpty: true }, inputLabel: { shrink: true } }, sx: { minWidth: 180 } };

export function PaperQueue() {
  const { org } = usePortal();
  const [state, setState] = useState('todo');
  const [kind, setKind] = useState('');
  const [q, setQ] = useState('');
  const [page, setPage] = useState(1);
  const [open, setOpen] = useParam('document');
  const [asking, setAsking] = useState(false);
  const words = useDebounced(q, 300);
  const settings = useApi<Settings>(settingsPath(org.slug)).data;
  const { data, error, reload } = useApi<Papers>(papersPath(org.slug, { state, kind, q: words, page: String(page) }));
  const first = (set: (v: string) => void) => text((v) => { set(v); setPage(1); });
  return (
    <Stack spacing={2}>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
        <TextField label="Search by address" value={q} onChange={first(setQ)} type="search" sx={{ flexGrow: 1 }} />
        <TextField select label="Document" value={kind} onChange={first(setKind)} {...LOOK}>
          <MenuItem value="">Every document</MenuItem>
          {settings?.kinds.map((k) => <MenuItem key={k.key} value={k.key}>{k.label}</MenuItem>)}
        </TextField>
        <TextField select label="State" value={state} onChange={first(setState)} {...LOOK}>
          <MenuItem value="">All</MenuItem>
          {Object.entries(STATES).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        {settings?.ready && <Button variant="contained" onClick={() => setAsking(true)}>Ask for documents</Button>}
      </Stack>
      {settings?.ready === false && <Alert severity="warning">Documents cannot be sent yet: this server has no key to seal them with (ADMIN_SEAL_KEY). Ask the DashApp team.</Alert>}
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : data.items.length === 0 ? <Empty>No documents here.</Empty> : (
        <ScrollBox label="Documents">
          <Table aria-label="Documents">
            <TableHead><TableRow>{['Person', 'Document', 'Number', 'State', 'Sent'].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
            <TableBody>
              {data.items.map((p) => (
                <OpenRow key={p.id} onOpen={() => setOpen(p.id)} aria-label={`Open ${p.label} of ${p.person}`}>
                  <TableCell>{p.name ? `${p.name} (${p.person})` : p.person}</TableCell>
                  <TableCell>{p.label}</TableCell>
                  <TableCell>{p.number || '—'}</TableCell>
                  <TableCell><PaperStatus of={p} /></TableCell>
                  <TableCell>{p.sentAt ? formatDateTime(p.sentAt) : '—'}</TableCell>
                </OpenRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {data && data.total > data.pageSize && <Pagination count={Math.ceil(data.total / data.pageSize)} page={page} onChange={(_, next) => setPage(next)} />}
      {open && <PaperDialog id={open} kinds={settings?.kinds ?? []} onClose={() => { setOpen(null); reload(); }} />}
      {asking && <AskDialog settings={settings!} onClose={() => setAsking(false)} onAsked={() => { setAsking(false); reload(); }} />}
    </Stack>
  );
}

function AskDialog({ settings, onClose, onAsked }: Readonly<{ settings: Settings; onClose: () => void; onAsked: () => void }>) {
  const { org } = usePortal();
  const members = useApi<{ items: Person[] }>(membersPath(org.slug)).data?.items ?? [];
  const form = useSchemaForm(askSchema, {
    defaultValues: { people: [] as string[], kinds: [] as string[], note: '', dueOn: '' },
    onSubmit: async (v) => {
      const { asked, skipped } = await askPeople(org.slug, v);
      if (asked > 0) notifySuccess(`Asked. Documents asked for: ${asked}.`);
      if (skipped.length > 0) notifyWarning(skipped.map((s) => `${s.person}, ${s.label}: ${s.why}`).join(' '));
      onAsked();
    },
  });
  return (
    <FormDialog title="Ask for documents" description="Each person gets one email. Members send the document here; the team adds those of a partner's people." form={form} submitLabel="Ask" busyLabel="Asking…" onClose={onClose}>
      <FormAutocomplete name="people" label="People" hint="Members, or addresses of people who work for a partner" multiple freeSolo options={members.filter((m) => m.status === 'active').map((m) => ({ value: m.email, label: nameOf(m) }))} />
      <FormCheckboxes name="kinds" label="Documents" options={settings.kinds.filter((k) => k.on).map((k) => ({ value: k.key, label: k.label }))} />
      <FormText name="note" label="Message" hint="Say why you need it." multiline minRows={2} />
      <FormDate name="dueOn" label="Needed by" />
    </FormDialog>
  );
}
