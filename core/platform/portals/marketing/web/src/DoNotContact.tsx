/** The do-not-contact list: addresses marketing never writes to, why, and who said so. */
import {
  canManage, DetailDrawer, formatDate, formatDateTime, FormDialog, FormSelect, FormText, KeyValues, notifySuccess, notifyWarning, ScrollBox, SectionHeader, StatusChip,
  useApi, useConfirm, useDebounced, usePortal, useSchemaForm, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, Empty, Loading, plural, Problem, useRun } from './common.tsx';
import { addBlocked, blockedPath, changeBlocked, type Blocked, type BlockedPage } from './doNotContactApi.ts';
import { blockedNoteSchema, blockedSchema } from './schemas.ts';

const REASONS: Record<string, { label: string; tone: Tone }> = {
  unsubscribed: { label: 'Unsubscribed', tone: 'warn' }, bounced: { label: 'Emails come back', tone: 'bad' }, complaint: { label: 'Reported as spam', tone: 'bad' },
  'do-not-contact': { label: 'Do not contact', tone: 'neutral' },
};
const SOURCES: Record<string, string> = {
  team: 'The team', import: 'A file', link: 'The unsubscribe link', reply: 'An answer by email', whatsapp: 'STOP on WhatsApp', report: 'The mail or WhatsApp provider',
};
/** What a person said themselves; only an owner or admin takes it back. */
const OWN = ['unsubscribed', 'complaint'];
const shown = (b: Pick<Blocked, 'channel' | 'address'>) => (b.channel === 'email' ? b.address : `… ${b.address}`);

export function DoNotContact({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const [typed, setTyped] = useState('');
  const [ask, setAsk] = useState({ why: '', lifted: false, page: 1 });
  const [adding, setAdding] = useState(false);
  const [open, setOpen] = useState<Blocked | null>(null);
  const [busy, run] = useRun();
  const q = useDebounced(typed.trim(), 300);
  const list = useApi<BlockedPage>(blockedPath(org.slug, { q, ...ask }));
  const d = list.data;
  const manager = canManage(session, org);

  const move = async (b: Blocked) => {
    const lifted = !b.lifted;
    const sure = await confirm(lifted
      ? { title: `Write to ${shown(b)} again?`, message: 'Marketing reaches this address again. Do it only when the person said so.', confirmLabel: 'Take off the list' }
      : { title: `Stop writing to ${shown(b)}?`, confirmLabel: 'Put back on the list' });
    if (sure && await run(() => changeBlocked(org.slug, b.id, { lifted }), lifted ? 'Taken off the list.' : 'Back on the list.')) list.reload();
  };

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Campaigns, sequences and win-back lists leave these addresses out. People who unsubscribe or write STOP, and addresses whose emails come back, are added by themselves."
        actions={<Button variant="contained" onClick={() => setAdding(true)}>Add addresses</Button>}
      />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '2fr 1fr auto' }, alignItems: 'start' }}>
        <TextField label="Search or check an address" value={typed} onChange={(e) => { setTyped(e.target.value); setAsk({ ...ask, page: 1 }); }} size="small" helperText="Type a whole email address or phone number to see whether marketing may write to it." />
        <TextField select label="Reason" value={ask.why} onChange={(e) => setAsk({ ...ask, why: e.target.value, page: 1 })} size="small" slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          <MenuItem value="">Every reason</MenuItem>
          {Object.entries(REASONS).map(([key, r]) => <MenuItem key={key} value={key}>{r.label} ({d?.counts[key] ?? 0})</MenuItem>)}
        </TextField>
        <FormControlLabel control={<Switch checked={ask.lifted} onChange={(_, lifted) => setAsk({ ...ask, lifted, page: 1 })} />} label="Show the ones taken off" />
      </Box>
      {d?.asked && <Alert severity={d.asked.why ? 'warning' : 'success'}>{d.asked.why ? `Marketing does not write to ${d.asked.address}: ${d.asked.why}.` : `Marketing may write to ${d.asked.address}.`}</Alert>}
      {!d && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {d && d.items.length === 0 && <Empty>{ask.lifted ? 'Nothing was taken off the list.' : 'No address is on the list here.'}</Empty>}
      {d && d.items.length > 0 && (
        <ScrollBox label="Addresses marketing does not write to">
          <Table size="small" aria-label="Addresses marketing does not write to">
            <TableHead><TableRow><TableCell>Address</TableCell><TableCell>Reason</TableCell><TableCell>From</TableCell><TableCell>Since</TableCell><TableCell>Note</TableCell><TableCell /></TableRow></TableHead>
            <TableBody>
              {d.items.map((b) => (
                <TableRow key={b.id} hover>
                  <TableCell sx={{ overflowWrap: 'anywhere' }}>{shown(b)}<Typography variant="caption" color="text.secondary" component="div">{b.channel === 'email' ? 'Email' : 'WhatsApp'}</Typography></TableCell>
                  <TableCell><StatusChip {...REASONS[b.reason]!} /></TableCell>
                  <TableCell>{SOURCES[b.source]}</TableCell>
                  <TableCell>{formatDate(b.createdAt)}</TableCell>
                  <TableCell sx={{ overflowWrap: 'anywhere' }}>{b.note || '—'}</TableCell>
                  <TableCell align="right">
                    <Button size="small" onClick={() => setOpen(b)} aria-label={`Details of ${shown(b)}`}>Details</Button>
                    {(b.lifted || manager || !OWN.includes(b.reason)) && <Button size="small" disabled={busy} onClick={() => void move(b)} aria-label={`${b.lifted ? 'Put back' : 'Take off'} ${shown(b)}`}>{b.lifted ? 'Put back' : 'Take off'}</Button>}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {d && d.total > d.pageSize && <Pagination count={Math.ceil(d.total / d.pageSize)} page={ask.page} onChange={(_, page) => setAsk({ ...ask, page })} aria-label="Pages of addresses" />}
      {adding && <AddDialog onClose={() => setAdding(false)} onDone={() => { setAdding(false); list.reload(); }} />}
      {open && <Details entry={open} onClose={() => setOpen(null)} onDone={() => { setOpen(null); list.reload(); }} />}
    </Stack>
  );
}

function AddDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(blockedSchema, {
    defaultValues: { addresses: '', why: 'do-not-contact', note: '', fromFile: false },
    onSubmit: async (v) => {
      const a = await addBlocked(org.slug, v);
      const already = a.already > 0 ? ` ${a.already} on the list already.` : '';
      if (a.bad > 0) notifyWarning(`${plural(a.added, 'address', 'addresses')} added.${already} ${a.bad} could not be read: ${a.badOnes.join(', ')}.`);
      else notifySuccess(`${plural(a.added, 'address', 'addresses')} added.${already}`);
      onDone();
    },
  });
  const pick = async (file: File) => {
    form.setValue('addresses', await file.text(), { shouldValidate: true });
    form.setValue('fromFile', true);
  };
  return (
    <FormDialog title="Add addresses" description="They get no campaign, sequence or win-back message any more. Receipts and other mail about an order still go out." submitLabel="Add to the list" onClose={onClose} form={form}>
      <FormText name="addresses" label="Email addresses and phone numbers" hint="One a line or with commas between them, up to 5,000. A pasted table works too: only the addresses are taken." multiline minRows={4} maxRows={10} />
      <div>
        <Button variant="outlined" component="label">
          Read a file
          <input hidden type="file" accept=".csv,.txt" aria-label="File with addresses" onChange={(e) => { const [file] = [...e.target.files!]; e.target.value = ''; if (file) void pick(file); }} />
        </Button>
      </div>
      <FormSelect name="why" label="Reason" options={choices(Object.fromEntries(Object.entries(REASONS).map(([k, r]) => [k, r.label])))} />
      <FormText name="note" label="Note (optional)" />
    </FormDialog>
  );
}

function Details({ entry, onClose, onDone }: Readonly<{ entry: Blocked; onClose: () => void; onDone: () => void }>) {
  const [editing, setEditing] = useState(false);
  return (
    <DetailDrawer open onClose={onClose} title={shown(entry)} subtitle={REASONS[entry.reason]!.label}>
      <Stack spacing={2}>
        <KeyValues items={[['From', SOURCES[entry.source]!], ['Note', entry.note || null]]} />
        <div><Button variant="outlined" onClick={() => setEditing(true)}>Change the note</Button></div>
        <Typography variant="h3" component="h3">What happened</Typography>
        <div>
          {entry.history.map((h) => <Typography key={`${h.at}-${h.what}`} variant="body2" sx={{ py: 0.5, overflowWrap: 'anywhere' }}>{formatDateTime(h.at)} · {h.what} · {h.by}</Typography>)}
        </div>
      </Stack>
      {editing && <NoteDialog entry={entry} onClose={() => setEditing(false)} onDone={onDone} />}
    </DetailDrawer>
  );
}

function NoteDialog({ entry, onClose, onDone }: Readonly<{ entry: Blocked; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(blockedNoteSchema, {
    defaultValues: { note: entry.note },
    onSubmit: async ({ note }) => {
      await changeBlocked(org.slug, entry.id, { note });
      notifySuccess('Note saved.');
      onDone();
    },
  });
  return <FormDialog title="Change the note" submitLabel="Save" onClose={onClose} form={form}><FormText name="note" label="Note" multiline minRows={2} /></FormDialog>;
}
