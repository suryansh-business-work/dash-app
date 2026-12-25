/**
 * Service areas: where the business serves people. Each location has zones with their PIN codes and a launch (planned,
 * coming soon, live, paused, closed). Type a PIN code to see who serves it; the website asks the same question.
 */
import {
  Card, Empty, errorMessage, Form, formatDate, FormDialog, FormRows, FormSubmit, FormText, Loading, notifySuccess, Problem, SectionHeader, StatusChip, useApi, useChoices, usePortal, useSchemaForm,
  type PortalRecord, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Viewer } from './Viewer.tsx';
import { allPath, bool, findPin, saveZones, str, suggestZones, zonesOf, type Page, type Served, type Zone } from './api.ts';
import { ReadOnly, useManager } from './common.tsx';
import { Lines } from './people.tsx';
import { pinSchema, zonesSchema } from './schemas.ts';

const TONE: Record<string, Tone> = { live: 'good', 'coming-soon': 'info', paused: 'warn', closed: 'bad' };
const LIVE = 'live';

function Launch({ status, date }: Readonly<{ status: string; date: string }>) {
  const names = useChoices('locations', 'launchStatus');
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
      <StatusChip label={names.label(status)} tone={TONE[status]} />
      {date && <Typography variant="caption" color="text.secondary">{formatDate(date)}</Typography>}
    </Stack>
  );
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

export function ServiceAreas({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const places = useApi<Page>(allPath(org.slug, 'locations', 'name'));
  const [editing, setEditing] = useState<PortalRecord | null>(null);
  if (places.error && !places.data) return <Problem error={places.error} retry={places.reload} />;
  if (!places.data) return <Loading />;
  const { items } = places.data;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The zones each location serves, with their PIN codes, and whether it is live yet. The launch itself is set on the location." />
      {!manager && <ReadOnly />}
      <PinCheck />
      <Card title="Locations">
        {items.length === 0 ? <Empty>No locations yet. Add one under Locations first.</Empty> : (
          <Lines
            label="Service areas"
            heads={['Location', 'City', 'Launch', 'Serves', 'Zones']}
            rows={items.map((r) => {
              const zones = zonesOf(r.values.zones);
              const pins = zones.reduce((n, z) => n + z.pins.length, 0);
              return {
                id: r.id,
                cells: [
                  <Stack key="n" direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                    <span>{str(r.values.name)}</span>
                    {!bool(r.values.active) && <StatusChip label="Off" />}
                  </Stack>,
                  str(r.values.city) || '—',
                  <Launch key="l" status={str(r.values.launchStatus) || LIVE} date={str(r.values.launchDate)} />,
                  zones.length === 0 ? 'No zones yet' : `${plural(zones.length, 'zone')}, ${plural(pins, 'PIN code')}`,
                  <Button key="e" size="small" color="inherit" onClick={() => setEditing(r)} aria-label={`${manager ? 'Edit' : 'See'} zones: ${str(r.values.name)}`}>{manager ? 'Edit zones' : 'See zones'}</Button>,
                ],
              };
            })}
          />
        )}
      </Card>
      {editing && manager && (
        <ZonesDialog
          place={editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            places.reload();
          }}
        />
      )}
      {editing && !manager && (
        <Viewer title={`Zones of ${str(editing.values.name)}`} onClose={() => setEditing(null)}>
          {zonesOf(editing.values.zones).length === 0 ? <Empty>No zones yet.</Empty> : (
            <Lines label="Zones" heads={['Zone', 'PIN codes']} rows={zonesOf(editing.values.zones).map((z) => ({ id: z.name, cells: [z.name, z.pins.join(', ')] }))} />
          )}
        </Viewer>
      )}
    </Stack>
  );
}

/** "Do we serve this PIN code?" */
function PinCheck() {
  const { org } = usePortal();
  const [answer, setAnswer] = useState<Served | null>(null);
  const form = useSchemaForm(pinSchema, {
    defaultValues: { pin: '' },
    onSubmit: async ({ pin }) => {
      setAnswer(null);
      setAnswer(await findPin(org.slug, pin));
    },
  });
  return (
    <Card title="Check a PIN code">
      <Form form={form} label="Check a PIN code" sx={{ mb: answer ? 1.5 : 0 }}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
          <FormText name="pin" label="PIN code" fullWidth={false} />
          <FormSubmit variant="outlined" busyLabel="Checking…" sx={{ minHeight: 40 }}>Check</FormSubmit>
        </Stack>
      </Form>
      {answer && (
        <Stack spacing={1}>
          <Alert severity={answer.served ? 'success' : 'warning'}>{answer.served ? `${answer.pin} is served.` : `${answer.pin} is not served yet.`}</Alert>
          {answer.places.map((p) => (
            <Stack key={p.id} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography variant="body2">{[p.name, p.zone, p.note].filter(Boolean).join(' · ')}</Typography>
              <Launch status={p.status} date={p.launchDate ?? ''} />
            </Stack>
          ))}
        </Stack>
      )}
    </Card>
  );
}

/** A zone as it is typed: its codes in one line. */
type Row = { name: string; pins: string };
const toRow = (z: Zone): Row => ({ name: z.name, pins: z.pins.join(', ') });
const toZone = (r: Row): Zone => ({ name: r.name.trim(), pins: r.pins.split(/[,;\n]+/).map((p) => p.trim()).filter(Boolean) });
/** The rows with the suggested zones that are not there yet, and only codes no zone has. */
export function withSuggested(rows: readonly Row[], found: readonly Zone[]): Row[] {
  const kept = rows.map(toZone).filter((z) => z.name || z.pins.length > 0);
  const names = new Set(kept.map((z) => z.name.toLowerCase()));
  const taken = new Set(kept.flatMap((z) => z.pins));
  const fresh = found
    .filter((z) => !names.has(z.name.toLowerCase()))
    .map((z) => ({ ...z, pins: z.pins.filter((p) => !taken.has(p)) }))
    .filter((z) => z.pins.length > 0);
  return [...kept, ...fresh].map(toRow);
}

function ZonesDialog({ place, onClose, onDone }: Readonly<{ place: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const v = place.values;
  const form = useSchemaForm(zonesSchema, {
    defaultValues: { zones: zonesOf(v.zones).map(toRow) },
    onSubmit: async ({ zones }) => {
      await saveZones(org.slug, place, zones.map(toZone));
      notifySuccess('Zones saved.');
      onDone();
    },
  });
  const [asking, setAsking] = useState(false);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const suggest = async () => {
    setAsking(true);
    setNote(null);
    try {
      const { zones } = await suggestZones(org.slug, { city: str(v.city), state: str(v.state), country: str(v.country) });
      form.setValue('zones', withSuggested(form.getValues('zones'), zones), { shouldDirty: true });
      setNote({ ok: true, text: 'Check what the AI found before you save: a code can be wrong.' });
    } catch (error) {
      setNote({ ok: false, text: errorMessage(error) });
    } finally {
      setAsking(false);
    }
  };
  return (
    <FormDialog
      title={`Zones of ${str(v.name)}`}
      description="Name each neighbourhood and list its PIN codes, separated by commas."
      submitLabel="Save zones"
      maxWidth="md"
      disabled={asking}
      form={form}
      onClose={onClose}
    >
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Button variant="outlined" color="inherit" disabled={asking || !str(v.city)} onClick={() => void suggest()}>{asking ? 'Asking the AI…' : 'Suggest zones with AI'}</Button>
        {!str(v.city) && <Typography variant="caption" color="text.secondary">Give the location a city first.</Typography>}
      </Stack>
      {note && <Alert severity={note.ok ? 'info' : 'error'}>{note.text}</Alert>}
      <FormRows<Row> name="zones" label="Zones" newRow={() => ({ name: '', pins: '' })} max={200} addLabel="Add a zone" rowTitle={(_, i) => `Zone ${i + 1}`}>
        {(nameOf) => (
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
            <FormText name={nameOf('name')} label="Name" sx={{ flex: 1 }} />
            <FormText name={nameOf('pins')} label="PIN codes" multiline sx={{ flex: 2 }} />
          </Stack>
        )}
      </FormRows>
    </FormDialog>
  );
}
