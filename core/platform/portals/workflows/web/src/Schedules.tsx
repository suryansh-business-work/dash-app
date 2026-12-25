import {
  Card, Empty, FormCheckbox, FormDate, FormDialog, FormField, type FormFieldState, FormNumber, FormSelect, FormText, Loading, Problem, request, rules, ScrollBox, SectionHeader,
  useApi, useConfirm, useDebounced, usePortal, useSchemaForm, withQuery, y, t,
} from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useId, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { at, flowPage, runPage, type Catalog, type Input, type Schedule } from './api.ts';
import { Scroll, useAct, when, More } from './common.tsx';
import { InputsForm, inputsSchema, inputValues } from './Inputs.tsx';
import { DAYS, described, EVERY, read, written, type Plain } from './times.ts';

const ZONES = Intl.supportedValuesOf('timeZone');
const blank = () => ({
  workflow: '', name: '', cron: '0 9 * * *', zone: Intl.DateTimeFormat().resolvedOptions().timeZone, inputs: {}, startsOn: '', endsOn: '', maxRuns: 0,
  enabled: true, version: 0,
});
const scheduleSchema = (inputsOf: (workflow: string) => Input[]) => y.object({
  name: rules.text().required('Give it a name.'), workflow: y.string().required('Pick a workflow that is live.'),
  inputs: y.object().when('workflow', ([id]) => inputsSchema(inputsOf(id))),
  cron: y.string().trim().required('Say when it runs.'), zone: y.string().trim().required('Enter a time zone.'),
  startsOn: rules.day(),
  endsOn: rules.day().when('startsOn', ([first], day) => day.test('order', 'The last day is before the first.', (last) => !last || last >= first)),
  maxRuns: y.number().default(0).integer().min(0, 'This cannot be below 0.'), enabled: y.boolean().defined(), version: y.number().defined(),
});

/** When it runs: every so often in words, or the five fields themselves. */
function When({ value, onChange, onBlur, inputRef, error }: FormFieldState<string>) {
  const [plain, setPlain] = useState<Plain>(() => read(value));
  const set = (patch: Partial<Plain>) => {
    const next = { ...plain, ...patch };
    setPlain(next);
    if (next.every !== 'custom') onChange(written(next));
  };
  const number = (key: 'step' | 'minute' | 'day', label: string, min: number, max: number) => (
    <TextField type="number" size="small" label={label} value={plain[key]} onChange={(e) => set({ [key]: Number(e.target.value) })} slotProps={{ htmlInput: { min, max } }} sx={{ width: 150 }} />
  );
  return (
    <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
      <TextField select size="small" label="Runs" value={plain.every} onChange={(e) => set({ every: e.target.value as Plain['every'] })} sx={{ minWidth: 170 }}>
        {Object.entries(EVERY).map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
      </TextField>
      {plain.every === 'minutes' && number('step', 'Minutes between', 1, 59)}
      {plain.every === 'hour' && number('minute', 'At minute', 0, 59)}
      {plain.every === 'month' && number('day', 'On day', 1, 31)}
      {['day', 'week', 'month'].includes(plain.every) && (
        <TextField type="time" size="small" label="At" value={plain.time} onChange={(e) => set({ time: e.target.value })} slotProps={{ inputLabel: { shrink: true } }} />
      )}
      {plain.every === 'week' && (
        <ToggleButtonGroup size="small" value={plain.days} onChange={(_, days: string[]) => { if (days.length) set({ days }); }} aria-label="Days">
          {DAYS.map((d) => <ToggleButton key={d} value={d}>{d}</ToggleButton>)}
        </ToggleButtonGroup>
      )}
      {plain.every === 'custom' && (
        <TextField
          label="Minute, hour, day, month, weekday" value={value} onChange={(e) => onChange(e.target.value)} onBlur={onBlur} inputRef={inputRef}
          error={Boolean(error)} helperText={error ?? 'Such as 30 9 * * mon-fri'} sx={{ minWidth: 260 }}
        />
      )}
      {error && plain.every !== 'custom' && <FormHelperText error>{error}</FormHelperText>}
    </Stack>
  );
}

/** The next times, worked out by the server. */
function Next({ org, cron, zone }: Readonly<{ org: string; cron: string; zone: string }>) {
  const query = useDebounced(new URLSearchParams({ cron, zone }).toString(), 400);
  const { data, error } = useApi<{ next: Array<{ at: string; local: string }> }>(withQuery(at(org, 'flow-schedules/preview'), query));
  if (error) return <Typography variant="caption" color="error">{error.message}</Typography>;
  return <Typography variant="caption" color="text.secondary">{data ? `Next: ${data.next.map((n) => n.local.replace('T', ' ')).join(', ')}` : 'Working out the next times…'}</Typography>;
}

function ScheduleDialog({ org, old, workflows, onClose, onSaved }: Readonly<{
  org: string; old: Schedule | null; workflows: Catalog['workflows']; onClose: () => void; onSaved: () => void;
}>) {
  const zones = useId();
  const inputsOf = (id: string) => workflows.find((w) => w.id === id)?.inputs ?? [];
  const form = useSchemaForm(scheduleSchema(inputsOf), {
    defaultValues: old ? { ...old, inputs: inputValues(inputsOf(old.workflow), old.inputs) } : blank(),
    onSubmit: async (body) => {
      await request(at(org, old ? `flow-schedules/${old.id}` : 'flow-schedules'), { method: old ? 'PUT' : 'POST', body });
      onSaved();
      onClose();
    },
  });
  const [workflow, cron, zone] = form.watch(['workflow', 'cron', 'zone']);
  return (
    <FormDialog title={old ? 'Change the schedule' : 'New schedule'} maxWidth="md" onClose={onClose} form={form}>
      <FormText name="name" label="Name" required />
      <FormSelect
        name="workflow" label="Workflow" required hint={workflows.length ? undefined : 'Make a workflow live first.'} options={workflows.map((w) => ({ value: w.id, label: w.name }))}
        onChange={(id) => form.setValue('inputs', inputValues(inputsOf(id)))}
      />
      <InputsForm key={workflow} at="inputs." inputs={inputsOf(workflow)} />
      <FormField<string> name="cron">{(field) => <When {...field} />}</FormField>
      <Next org={org} cron={cron} zone={zone} />
      <FormCheckbox name="enabled" label="On" />
      <More title={t('Time zone and limits')}>
        <FormText name="zone" label="Time zone" slotProps={{ htmlInput: { list: zones } }} />
        <datalist id={zones}>{ZONES.map((z) => <option key={z} value={z} />)}</datalist>
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <FormDate name="startsOn" label="First day" fullWidth={false} />
          <FormDate name="endsOn" label="Last day" fullWidth={false} />
          <FormNumber name="maxRuns" label="Stop after so many runs" fullWidth={false} hint="0 = it goes on" slotProps={{ htmlInput: { min: 0 } }} />
        </Stack>
      </More>
    </FormDialog>
  );
}

/** Live workflows on a clock. Owners and admins set them; everyone sees them. */
export function Schedules({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const { data, error, reload } = useApi<{ items: Schedule[]; mayManage: boolean }>(at(org.slug, 'flow-schedules'));
  const catalog = useApi<Catalog>(at(org.slug, 'flow-catalog'));
  const [open, setOpen] = useState<Schedule | 'new' | null>(null);
  const workflows = catalog.data?.workflows ?? [];
  const one = (id: string) => at(org.slug, `flow-schedules/${id}`);
  const toggle = async (s: Schedule) => {
    await act(() => request(one(s.id), { method: 'PUT', body: { ...s, enabled: !s.enabled } }));
    reload();
  };
  const remove = async (s: Schedule) => {
    if (!(await confirm({ title: `Delete ${s.name}?`, message: 'The workflow stays.', confirmLabel: 'Delete', destructive: true }))) return;
    await act(() => request(one(s.id), { method: 'DELETE' }), 'Deleted');
    reload();
  };
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Workflows that start on their own at set times, in the time zone you choose."
        actions={data?.mayManage && <Button variant="contained" color="inherit" size="small" startIcon={<Add />} onClick={() => setOpen('new')}>New schedule</Button>}
      />
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : data.items.length === 0 ? <Empty>No schedules yet.</Empty> : (
        <Card>
          <Scroll>
            <ScrollBox label="Schedules">
              <Table size="small" aria-label="Schedules">
                <TableHead>
                  <TableRow><TableCell>On</TableCell><TableCell>Schedule</TableCell><TableCell>When</TableCell><TableCell>Next</TableCell><TableCell>Last</TableCell><TableCell align="right">Runs</TableCell><TableCell /></TableRow>
                </TableHead>
                <TableBody>
                  {data.items.map((s) => (
                    <TableRow key={s.id}>
                      <TableCell><Switch size="small" checked={s.enabled} disabled={busy || !data.mayManage} onChange={() => void toggle(s)} slotProps={{ input: { 'aria-label': `${s.name} is on` } }} /></TableCell>
                      <TableCell>
                        <Typography variant="body2" sx={{ fontWeight: 600 }}>{s.name}</Typography>
                        <Link component={RouterLink} to={flowPage(org.slug, s.workflow)} variant="caption" color="inherit">{workflows.find((w) => w.id === s.workflow)?.name ?? 'Its workflow'}</Link>
                        {s.note && <Typography variant="caption" color="error" component="div">{s.note}</Typography>}
                      </TableCell>
                      <TableCell>{described(s.cron)}<Typography variant="caption" color="text.secondary" component="div">{s.zone}</Typography></TableCell>
                      <TableCell>{when(s.nextAt)}</TableCell>
                      <TableCell>{s.lastRun ? <Link component={RouterLink} to={runPage(org.slug, s.lastRun)} color="inherit">{when(s.lastAt)}</Link> : '—'}</TableCell>
                      <TableCell align="right">{s.maxRuns ? `${s.runs} of ${s.maxRuns}` : s.runs}</TableCell>
                      <TableCell align="right">
                        {data.mayManage && (
                          <Box sx={{ whiteSpace: 'nowrap' }}>
                            <Button size="small" color="inherit" aria-label={`Change ${s.name}`} onClick={() => setOpen(s)}>Change</Button>
                            <Button size="small" color="error" aria-label={`Delete ${s.name}`} disabled={busy} onClick={() => void remove(s)}>Delete</Button>
                          </Box>
                        )}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
          </Scroll>
        </Card>
      )}
      {open && <ScheduleDialog org={org.slug} old={open === 'new' ? null : open} workflows={workflows} onClose={() => setOpen(null)} onSaved={reload} />}
    </Stack>
  );
}
