/** Win back: customers nobody has seen for a while, how the calls with them went, and a list for the ones picked. */
import {
  formatDate, formatDateTime, formatMoney, FormDialog, FormSelect, FormText, KeyValues, notifySuccess, SectionHeader, useApi, useConfirm, useDebounced, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, Empty, FormRecord, Loading, plural, Problem, useRun } from './common.tsx';
import { said } from './Found.tsx';
import { callSchema, onListSchema } from './schemas.ts';
import { bringCustomers, callsPath, deskPath, putOnList, writeCall, type CallNote, type Desk, type Inactive } from './winbackApi.ts';

const OUTCOMES: Record<string, string> = { reached: 'Reached', 'no-answer': 'No answer', 'call-back': 'Call back later', 'not-interested': 'Not interested', note: 'Note, no call' };
const LONGEST = 365;

export function Winback({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [typed, setTyped] = useState({ days: '90', q: '' });
  const [called, setCalled] = useState('');
  const [everyone, setEveryone] = useState(false);
  const [page, setPage] = useState(1);
  const [ticked, setTicked] = useState<string[]>([]);
  const [calling, setCalling] = useState<Inactive | null>(null);
  const [adding, setAdding] = useState(false);
  const [busy, run] = useRun();
  const confirm = useConfirm();
  const { days, q } = useDebounced(typed);
  const window = Number(days);
  const fits = Number.isInteger(window) && window >= 1 && window <= LONGEST;
  const desk = useApi<Desk>(fits ? deskPath(org.slug, { days: window, called, everyone, q, page }) : null);
  const d = desk.data;
  /** Other people are listed now: from the first page, with nobody picked. */
  const again = () => {
    setPage(1);
    setTicked([]);
  };
  const bring = async () => {
    if (!(await confirm({ title: 'Make contacts of all customers?', message: 'Customers other portals know become contacts here, so audiences can filter them by what they bought and when they came by. Who asked not to get offers is left out.', confirmLabel: 'Make contacts' }))) return;
    const done = await run(async () => {
      const a = await bringCustomers(org.slug);
      const rest = a.left > 0 ? ` ${a.left} more wait: press it again.` : '';
      notifySuccess(`${plural(a.made, 'new contact', 'new contacts')}, ${a.leftOut} left out.${rest}`);
    });
    if (done) desk.reload();
  };
  const free = d?.items.filter((p) => !p.held).map((p) => p.id) ?? [];
  const tick = (id: string, on: boolean) => setTicked(on ? [...ticked, id] : ticked.filter((x) => x !== id));
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Customers who did not buy, book or come by for a while. Call them, write down how it went, and put the ones you pick on an audience list."
        actions={<Button disabled={busy} onClick={() => void bring()}>Make contacts of all customers</Button>} />
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 180px), 1fr))', alignItems: 'start' }}>
        <TextField
          label="Not seen for (days)" type="number" value={typed.days} onChange={(e) => { setTyped({ ...typed, days: e.target.value }); again(); }}
          error={!fits} helperText={fits ? undefined : 'Enter 1 to 365 days'} slotProps={{ htmlInput: { min: 1, max: LONGEST } }}
        />
        <TextField select label="Calls" value={called} onChange={(e) => { setCalled(e.target.value); again(); }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          <MenuItem value="">Called or not</MenuItem>
          <MenuItem value="never">Never called</MenuItem>
          <MenuItem value="yes">Called before</MenuItem>
        </TextField>
        <TextField label="Search" value={typed.q} onChange={(e) => { setTyped({ ...typed, q: e.target.value }); again(); }} placeholder="Name, email, phone or city" />
        <FormControlLabel control={<Switch checked={everyone} onChange={(_, on) => { setEveryone(on); again(); }} />} label="Also contacts who never bought" />
      </Box>
      {desk.error && <Problem error={desk.error} retry={desk.reload} />}
      {!d && desk.loading && <Loading />}
      {d && d.total === 0 && <Empty>Nobody fits. Try fewer days, or look at people with and without calls.</Empty>}
      {d && d.total > 0 && (
        <Stack direction="row" spacing={1.5} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
          <Typography variant="body2" sx={{ flexGrow: 1 }}>{plural(d.total, 'person', 'people')} not seen for {plural(d.days, 'day', 'days')}</Typography>
          <FormControlLabel
            label="Pick everybody on this page"
            control={<Checkbox disabled={free.length === 0} checked={free.length > 0 && free.every((id) => ticked.includes(id))} onChange={(_, on) => setTicked(on ? free : [])} />}
          />
          <Button variant="contained" disabled={ticked.length === 0} onClick={() => setAdding(true)}>Put on a list</Button>
        </Stack>
      )}
      {d?.items.map((p) => (
        <Paper key={p.id} variant="outlined" sx={{ p: 2 }}>
          <Stack spacing={1.5}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Checkbox disabled={Boolean(p.held)} checked={ticked.includes(p.id)} onChange={(_, on) => tick(p.id, on)} slotProps={{ input: { 'aria-label': `Pick ${nameOf(p)}` } }} />
              <Typography variant="h3" component="h3" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{nameOf(p)}</Typography>
              <Button onClick={() => setCalling(p)}>{p.calls > 0 ? `Calls (${p.calls})` : 'Write down a call'}</Button>
            </Stack>
            <KeyValues
              columns={3}
              items={([
                ['Last seen', p.lastSeen ? `${formatDate(p.lastSeen)}, ${plural(p.days, 'day', 'days')} ago` : `Never, known for ${plural(p.days, 'day', 'days')}`],
                ['Email', p.email], ['Phone', p.phone], ['City', p.city], ['Visits', p.visits > 0 ? String(p.visits) : ''], ['Spent', p.spent > 0 ? formatMoney(p.spent) : ''],
                ['Last call', p.lastCall ? told(p.lastCall) : ''],
              ] as Array<[string, string]>).filter(([, value]) => value)}
            />
            {p.held && <Typography variant="body2" color="text.secondary">Cannot go on a list. {p.held}</Typography>}
          </Stack>
        </Paper>
      ))}
      {d && d.total > d.pageSize && <Pagination count={Math.ceil(d.total / d.pageSize)} page={page} onChange={(_, to) => { setPage(to); setTicked([]); }} aria-label="Pages of people" />}
      {calling && <CallDialog person={calling} onClose={() => setCalling(null)} onDone={() => { setCalling(null); desk.reload(); }} />}
      {adding && <ListDialog ids={ticked} onClose={() => setAdding(false)} onDone={() => { setAdding(false); setTicked([]); desk.reload(); }} />}
    </Stack>
  );
}

const nameOf = (p: Inactive) => p.name || p.email || p.phone || 'Somebody without a name';
const told = (n: CallNote) => `${formatDate(n.createdAt)}: ${OUTCOMES[n.outcome] ?? n.outcome}`;

function CallDialog({ person, onClose, onDone }: Readonly<{ person: Inactive; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const log = useApi<{ notes: CallNote[] }>(callsPath(org.slug, person.id));
  const form = useSchemaForm(callSchema, {
    defaultValues: { outcome: 'reached', text: '' },
    onSubmit: async (v) => {
      await writeCall(org.slug, person.id, v);
      notifySuccess('Written down.');
      onDone();
    },
  });
  return (
    <FormDialog title={`Calls with ${nameOf(person)}`} submitLabel="Write down" onClose={onClose} form={form}>
      <FormSelect name="outcome" label="How it went" options={choices(OUTCOMES)} />
      <FormText name="text" label="What was said" multiline minRows={2} />
      {log.error && <Problem error={log.error} retry={log.reload} />}
      {log.data && log.data.notes.length === 0 && <Empty>No calls yet.</Empty>}
      {log.data?.notes.map((n) => (
        <Box key={n.id}>
          <Typography variant="body2" color="text.secondary">{formatDateTime(n.createdAt)} · {OUTCOMES[n.outcome] ?? n.outcome} · {n.by}</Typography>
          {n.text && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{n.text}</Typography>}
        </Box>
      ))}
    </FormDialog>
  );
}

function ListDialog({ ids, onClose, onDone }: Readonly<{ ids: string[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(onListSchema, {
    defaultValues: { audience: '' },
    onSubmit: async ({ audience }) => {
      said(await putOnList(org.slug, ids, audience));
      onDone();
    },
  });
  return (
    <FormDialog title="Put on a list" description={`${plural(ids.length, 'person', 'people')} picked. Somebody who is no contact yet becomes one. Campaigns to the list still leave out who opted out.`} submitLabel="Put on the list" onClose={onClose} form={form}>
      <FormRecord name="audience" module="audiences" label="List" hint="Not a fixed list: those never change." />
    </FormDialog>
  );
}
