/**
 * Repeating research: discoveries that start again on their own every 7, 14, 30 or 90 days, run as the person who set
 * them up. Each shows its next and last run, the discovery it last started and the last error; it can be paused,
 * resumed, run less or more often, or deleted.
 */
import { formatDateTime, FormDialog, FormSelect, StatusChip, useConfirm, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import CardContent from '@mui/material/CardContent';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { useOfferedLeadTypes } from '../common.tsx';
import { repeatChangeSchema, repeatSchema } from '../schemas.ts';
import { changeRepeat, createRepeat, deleteRepeat, discoveryError, EVERY_DAYS, listDiscoveries, listRepeats, type DiscoveryList, type Repeat, type RepeatList } from './api.ts';
import { discoveryDefaults, DiscoveryFields, SOURCE_NAMES } from './Discoveries.tsx';

const OFTEN = EVERY_DAYS.map((d) => ({ value: String(d), label: `Every ${d} days` }));

export function RepeatDialog({ org, data, onClose, onSaved }: Readonly<{ org: string; data: DiscoveryList; onClose: () => void; onSaved: () => void }>) {
  const types = useOfferedLeadTypes();
  const form = useSchemaForm(repeatSchema, {
    defaultValues: { ...discoveryDefaults(types[0]?.value ?? ''), everyDays: '30' },
    onSubmit: async ({ everyDays, ...body }) => {
      await createRepeat(org, body, everyDays).catch((e: unknown) => {
        throw new Error(discoveryError(e));
      });
      onSaved();
    },
  });
  return (
    <FormDialog
      title="Repeat a discovery"
      description="The discovery starts again on its own, as you, and queues what it finds for review. The first run is one period from now."
      submitLabel="Save"
      busyLabel="Saving…"
      form={form}
      onClose={onClose}
    >
      <FormSelect name="everyDays" label="How often" options={OFTEN} />
      <DiscoveryFields data={data} leadType={form.watch('leadType')} />
    </FormDialog>
  );
}

function OftenDialog({ org, repeat, onClose, onSaved }: Readonly<{ org: string; repeat: Repeat; onClose: () => void; onSaved: () => void }>) {
  const form = useSchemaForm(repeatChangeSchema, {
    defaultValues: { everyDays: String(repeat.everyDays) },
    onSubmit: async ({ everyDays }) => {
      await changeRepeat(org, repeat.id, { everyDays }).catch((e: unknown) => {
        throw new Error(discoveryError(e));
      });
      onSaved();
    },
  });
  return (
    <FormDialog title={`How often: ${repeat.label}`} description="The next run moves to one period from now." form={form} onClose={onClose}>
      <FormSelect name="everyDays" label="How often" options={OFTEN} />
    </FormDialog>
  );
}

export function RepeatCard({ repeat, onShow, onChanged, onOften, onDelete }: Readonly<{
  repeat: Repeat; onShow: (job: string) => void; onChanged: (paused: boolean) => Promise<void>; onOften: () => void; onDelete: () => Promise<void>;
}>) {
  const [error, setError] = useState('');
  const r = repeat.request;
  const act = (fn: () => Promise<void>) => () => fn().catch((e: unknown) => setError(discoveryError(e)));
  const { lastJob } = repeat;
  const next = repeat.paused || !repeat.nextRunAt ? 'Paused' : `Next run ${formatDateTime(repeat.nextRunAt)}`;
  return (
    <Card variant="outlined" aria-label={repeat.label}>
      <CardContent>
        <Stack spacing={1}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
            <Typography variant="subtitle1" sx={{ flexGrow: 1 }}>{repeat.label}</Typography>
            <StatusChip label={repeat.paused ? 'Paused' : `Every ${repeat.everyDays} days`} tone={repeat.paused ? 'neutral' : 'info'} />
          </Stack>
          <Typography variant="caption" color="text.secondary">
            {`${next} · last run ${repeat.lastRunAt ? formatDateTime(repeat.lastRunAt) : 'not yet'} · set up by ${repeat.createdBy}`}
          </Typography>
          {r && (
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }} aria-label="Request">
              <Chip size="small" label={[r.area, r.city].filter(Boolean).join(', ')} />
              {r.category && <Chip size="small" label={r.category} />}
              {r.keywords && <Chip size="small" label={`Keywords: ${r.keywords}`} />}
              {(r.sources ?? []).map((s) => <Chip key={s} size="small" label={SOURCE_NAMES[s] ?? s} />)}
            </Stack>
          )}
          {repeat.lastError && <Alert severity="error">{`Last run did not start: ${repeat.lastError}`}</Alert>}
          {error && <Alert severity="error">{error}</Alert>}
          <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
            {lastJob && <Button size="small" onClick={() => onShow(lastJob)}>Last candidates</Button>}
            <Button size="small" onClick={act(() => onChanged(!repeat.paused))}>{repeat.paused ? 'Resume' : 'Pause'}</Button>
            <Button size="small" onClick={onOften}>How often</Button>
            <Button size="small" color="error" onClick={act(onDelete)}>Delete</Button>
          </Stack>
        </Stack>
      </CardContent>
    </Card>
  );
}

export function RepeatsPanel({ org, onShow }: Readonly<{ org: string; onShow: (job: string) => void }>) {
  const [list, setList] = useState<RepeatList | null>(null);
  const [data, setData] = useState<DiscoveryList | null>(null);
  const [error, setError] = useState('');
  const [open, setOpen] = useState(false);
  const [often, setOften] = useState<Repeat | null>(null);
  const confirm = useConfirm();
  const load = useCallback(() => listRepeats(org).then(setList, (e: unknown) => setError(discoveryError(e))), [org]);
  useEffect(() => {
    void load();
    listDiscoveries(org).then(setData, (e: unknown) => setError(discoveryError(e)));
  }, [load, org]);
  const full = list != null && list.repeats.length >= list.most;
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>
          A repeating research starts the same discovery again every few days, as the person who set it up, and stops when they can no longer open the CRM.
        </Typography>
        <Button variant="contained" disabled={!data || !list || full} onClick={() => setOpen(true)}>Repeat a discovery</Button>
      </Stack>
      {full && <Alert severity="info">{`An organization keeps at most ${list.most} repeating researches. Delete one to add another.`}</Alert>}
      {error && <Alert severity="error">{error}</Alert>}
      {list?.repeats.length === 0 && <Typography color="text.secondary">Nothing repeats yet.</Typography>}
      {list?.repeats.map((r) => (
        <RepeatCard
          key={r.id}
          repeat={r}
          onShow={onShow}
          onChanged={async (paused) => { await changeRepeat(org, r.id, { paused }); await load(); }}
          onOften={() => setOften(r)}
          onDelete={async () => {
            const ok = await confirm({ title: `Delete “${r.label}”?`, message: 'It stops repeating. The discoveries it started and their candidates stay.', confirmLabel: 'Delete', destructive: true });
            if (!ok) return;
            await deleteRepeat(org, r.id);
            await load();
          }}
        />
      ))}
      {open && data && <RepeatDialog org={org} data={data} onClose={() => setOpen(false)} onSaved={() => { setOpen(false); void load(); }} />}
      {often && <OftenDialog org={org} repeat={often} onClose={() => setOften(null)} onSaved={() => { setOften(null); void load(); }} />}
    </Stack>
  );
}
