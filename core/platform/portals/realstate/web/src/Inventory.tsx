/** The stacking plan: every unit of a project floor by floor, coloured by where it stands, with holds and locks. */
import { Card, dateTimeText, FormDialog, notifySuccess, FormNumber, FormSelect, FormText, Stat, useApi, useChoices, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Inventory as Plan, UnitCard } from './api.ts';
import { act, Choice, Loaded, money, Page, send, Side, tone, useDesk, useOptions, useProject } from './common.tsx';

const ORDER = ['available', 'held', 'reserved', 'booked', 'sold', 'handed-over', 'blocked'];
const COLOURS: Record<string, string> = { good: 'success.main', warn: 'warning.main', info: 'info.main', bad: 'error.main', neutral: 'text.disabled' };

/** `apartment | 2bhk | 800 | east | corner` per line: what each position on a floor is. */
export function positions(text: string) {
  return text.split('\n').map((l) => l.trim()).filter(Boolean).map((line) => {
    const [kind = '', configuration = '', area = '', facing = '', corner = ''] = line.split('|').map((p) => p.trim());
    return { kind, configuration, carpetArea: Number(area), facing, corner: corner.toLowerCase() === 'corner' };
  });
}

export const generateSchema = y.object({
  tower: y.string().trim().max(20).default(''),
  floorFrom: y.number().typeError('Enter a floor').integer('Use a whole floor').min(-5, 'Use -5 or more').required('Enter a floor'),
  floorTo: y.number().typeError('Enter a floor').integer('Use a whole floor').max(200, 'Use 200 or less').required('Enter a floor')
    .min(y.ref('floorFrom'), 'Use the first floor or one above it'),
  positions: y.string().trim().required('Write one line for each unit on a floor.')
    .test('lines', 'Write kind | configuration | carpet area on every line, with an area above 0.', (v) => positions(String(v)).every((p) => p.kind && p.carpetArea > 0))
    .test('count', 'Use at most 40 units on a floor.', (v) => positions(String(v)).length <= 40),
  status: y.string().oneOf(['available', 'blocked']).default('available'),
});

function Generate({ project, towers, onClose, done }: Readonly<{ project: string; towers: string[]; onClose: () => void; done: () => void }>) {
  const desk = useDesk('inventory');
  const form = useSchemaForm(generateSchema, {
    defaultValues: { tower: towers[0] ?? '', floorFrom: '1', floorTo: '10', positions: 'apartment | 2bhk | 800 | east\napartment | 3bhk | 1100 | north | corner', status: 'available' },
    onSubmit: async (v: InferType<typeof generateSchema>) => {
      const made = await send<{ made: number; skipped: number }>('POST', desk.api('units/generate'), { ...v, project, positions: positions(v.positions) });
      notifySuccess(`${made.made} units made${made.skipped ? `, ${made.skipped} were there already` : ''}.`);
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="Make units" description="One unit for every line on every floor, numbered like A-1203." submitLabel="Make units" onClose={onClose}>
      <Side>
        {towers.length > 0 ? <FormSelect name="tower" label="Tower" options={towers.map((t) => ({ value: t, label: t }))} /> : <FormText name="tower" label="Tower" />}
        <FormSelect name="status" label="They start" options={[{ value: 'available', label: 'For sale' }, { value: 'blocked', label: 'Not for sale yet' }]} />
        <FormNumber name="floorFrom" label="From floor" hint="0 is the ground floor, -1 a basement" />
        <FormNumber name="floorTo" label="To floor" />
      </Side>
      <FormText name="positions" label="Units on each floor" multiline minRows={4} hint="kind | configuration | carpet area | facing | corner" />
    </FormDialog>
  );
}

export const holdSchema = y.object({
  buyer: y.string().required('Choose the buyer it is held for.'),
  hours: y.number().typeError('Enter hours').integer('Use whole hours').min(1, 'Hold for at least 1 hour').max(720, 'Hold for at most 720 hours').required('Enter hours'),
  note: y.string().trim().max(200).default(''),
});
export const noteSchema = y.object({ note: y.string().trim().required('Say why, for the team.').max(200) });

type Lock = { step: string; title: string };

function LockDialog({ unit, lock, onClose, done }: Readonly<{ unit: UnitCard; lock: Lock; onClose: () => void; done: () => void }>) {
  const desk = useDesk('inventory');
  const buyers = useOptions('buyers');
  const hold = lock.step === 'hold';
  const form = useSchemaForm(hold ? holdSchema : noteSchema, {
    defaultValues: { buyer: '', hours: '48', note: '' },
    onSubmit: async (v: Record<string, unknown>) => {
      await send('POST', desk.api(`units/${unit.id}/${lock.step}`), v);
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={`${lock.title} ${unit.number}`} submitLabel={lock.title} onClose={onClose}>
      {hold && <FormSelect name="buyer" label="For buyer" options={buyers} required />}
      {hold && <FormNumber name="hours" label="Hours" hint="It goes back on sale by itself after them." />}
      <FormText name="note" label="Note" required={!hold} />
    </FormDialog>
  );
}

const STEPS: Record<string, Lock[]> = {
  available: [{ step: 'hold', title: 'Hold' }, { step: 'reserve', title: 'Reserve' }, { step: 'block', title: 'Take off sale' }],
  held: [{ step: 'release', title: 'Release' }, { step: 'reserve', title: 'Reserve' }, { step: 'block', title: 'Take off sale' }],
  reserved: [{ step: 'release', title: 'Release' }, { step: 'free', title: 'Put on sale' }],
  blocked: [{ step: 'free', title: 'Put on sale' }],
};

function UnitPanel({ unit, done, close }: Readonly<{ unit: UnitCard; done: () => void; close: () => void }>) {
  const desk = useDesk('inventory');
  const [lock, setLock] = useState<Lock | null>(null);
  const plain = (s: Lock) => s.step === 'release' || s.step === 'free';
  const run = (s: Lock) => (plain(s) ? void act(() => send('POST', desk.api(`units/${unit.id}/${s.step}`), {}), `${unit.number}: done.`).then(done) : setLock(s));
  return (
    <Card title={`Unit ${unit.number}`} action={<Button onClick={close}>Close</Button>}>
      <Stack spacing={1}>
        <Box><Choice module="units" value={unit.status} /></Box>
        <Typography variant="body2">{[unit.configuration, unit.kind, `${unit.carpetArea} sq ft carpet`, unit.facing && `${unit.facing} facing`].filter(Boolean).join(' · ')}</Typography>
        <Typography variant="body2">{money(unit.price)}</Typography>
        {unit.who && <Typography variant="body2">For {unit.who}{unit.holdUntil && ` until ${dateTimeText(new Date(unit.holdUntil))}`}</Typography>}
        {unit.holdNote && <Typography variant="body2" color="text.secondary">{unit.holdNote}</Typography>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {(STEPS[unit.status] ?? []).map((s) => <Button key={s.step} variant="outlined" color="inherit" onClick={() => run(s)}>{s.title}</Button>)}
          {['available', 'held'].includes(unit.status) && <Button onClick={() => desk.open('quotes', `/new?unit=${unit.id}`)}>Cost sheet</Button>}
          {unit.status === 'available' && <Button onClick={() => desk.open('matching', `?unit=${unit.id}`)}>Find buyers</Button>}
          {unit.booking && <Button onClick={() => desk.open('bookings', `/${unit.booking}`)}>Open the booking</Button>}
        </Stack>
      </Stack>
      {lock && <LockDialog unit={unit} lock={lock} onClose={() => setLock(null)} done={done} />}
    </Card>
  );
}

function Tile({ u, pick }: Readonly<{ u: UnitCard; pick: (u: UnitCard) => void }>) {
  return (
    <Button
      onClick={() => pick(u)} variant="outlined" color="inherit" aria-label={`${u.number} ${u.configuration || u.kind} ${u.status}`}
      sx={{ minWidth: 86, flexDirection: 'column', alignItems: 'flex-start', borderLeft: 4, borderLeftColor: COLOURS[tone(u.status) ?? 'neutral'], textTransform: 'none' }}
    >
      <Typography variant="body2" sx={{ fontWeight: 700 }}>{u.number}</Typography>{' '}
      <Typography variant="caption" color="text.secondary">{u.configuration || u.kind}</Typography>
    </Button>
  );
}

function Stacking({ plan, reload }: Readonly<{ plan: Plan; reload: () => void }>) {
  const { label } = useChoices('units', 'status');
  const [picked, setPicked] = useState<string | null>(null);
  const all = plan.towers.flatMap((t) => t.floors.flatMap((f) => f.units));
  const unit = all.find((u) => u.id === picked);
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(140px, 1fr))' }}>
        <Stat label="Units" value={plan.total} />
        {ORDER.filter((s) => plan.counts[s]).map((s) => <Stat key={s} label={label(s)} value={plan.counts[s]} hint={money(plan.worth[s] ?? 0)} />)}
      </Box>
      {unit && <UnitPanel unit={unit} done={reload} close={() => setPicked(null)} />}
      {plan.total === 0 && <Typography color="text.secondary">No units yet. Make them floor by floor.</Typography>}
      {plan.towers.map((t) => (
        <Card key={t.name} title={t.name ? `Tower ${t.name}` : 'Units'}>
          <Stack spacing={1}>
            {[...t.floors].reverse().map((f) => (
              <Stack key={f.floor} direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="caption" sx={{ width: 56 }}>{f.floor === 0 ? 'Ground' : `Floor ${f.floor}`}</Typography>
                {f.units.map((u) => <Tile key={u.id} u={u} pick={(x) => setPicked(x.id)} />)}
              </Stack>
            ))}
          </Stack>
        </Card>
      ))}
    </Stack>
  );
}

export function Inventory({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('inventory');
  const { project, picker } = useProject('inventory');
  const state = useApi<Plan>(project ? desk.api('inventory', { project }) : null);
  const [making, setMaking] = useState(false);
  return (
    <Page title={title} description="Every unit floor by floor. Hold one for a buyer so nobody else sells it." actions={<Stack direction="row" sx={{ gap: 1 }}>{picker}<Button variant="contained" color="inherit" disabled={!project} onClick={() => setMaking(true)}>Make units</Button></Stack>}>
      {project ? <Loaded state={state}>{(plan) => <Stacking plan={plan} reload={state.reload} />}</Loaded> : <Typography color="text.secondary">Add a project first.</Typography>}
      {making && state.data && <Generate project={project} towers={state.data.project.towers} onClose={() => setMaking(false)} done={state.reload} />}
    </Page>
  );
}
