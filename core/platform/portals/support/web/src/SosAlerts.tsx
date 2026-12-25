/**
 * Urgent alerts: people who are in trouble right now, from the help page, the organization's app, or logged by an
 * agent from a call. While one waits, every open Support page shows it and rings (`SosBanner`). Here the queue, and one
 * alert's page (`?alert=<id>`): how to reach the person, where they are, taking it, and writing down how it ended.
 */
import {
  Card, errorMessage, type FileValue, formatDateTime, FormDialog, FormText, KeyValues, type PortalRecord, recordApi, type RecordPage, SectionHeader, sectionPath, useApi, useOrgStream, usePortal,
  useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { useEffect, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { alertToTicket, listPath, num, raiseAlert, resolveAlert, str, takeAlert } from './api.ts';
import { AttachPhotos, CallerFields, Chip, Files, filesOf, labelOf, Loading, Problem, useParam } from './common.tsx';
import { CustomerCard } from './Customers.tsx';
import { chime, useLiveReload } from './live.ts';
import { QueueTable, type Cells } from './QueueTable.tsx';
import { loggedAlertSchema, resolutionSchema } from './schemas.ts';

const STATUSES = [
  { value: 'open', label: 'Open' },
  { value: 'acknowledged', label: 'Acknowledged' },
  { value: 'resolved', label: 'Resolved' },
];
const CAME_FROM = [
  { value: 'web', label: 'Help page' },
  { value: 'app', label: 'App' },
  { value: 'agent', label: 'Logged by an agent' },
];
const RING_MS = 3_000;

/** On every Support page while an alert waits for someone: who it is, and a sound again and again until it is taken. */
export function SosBanner() {
  const { org } = usePortal();
  const list = useApi<RecordPage>(listPath(org.slug, 'sos-alerts', { status: 'open' }));
  const [quiet, setQuiet] = useState<string[]>([]);
  useOrgStream({ 'support.sos': list.reload }, { onResync: list.reload });
  const waiting = list.data?.items ?? [];
  const rings = waiting.some((a) => !quiet.includes(a.id));
  useEffect(() => {
    if (!rings) return undefined;
    chime();
    const timer = setInterval(chime, RING_MS);
    return () => clearInterval(timer);
  }, [rings]);
  if (!waiting.length) return null;
  const path = sectionPath(org.slug, 'sos');
  const first = waiting[0]!;
  return (
    <Alert
      severity="error"
      sx={{ mb: 2 }}
      action={
        <Stack direction="row" spacing={1}>
          {rings && <Button color="inherit" size="small" onClick={() => setQuiet(waiting.map((a) => a.id))}>Stop the sound</Button>}
          <Button color="inherit" size="small" component={RouterLink} to={waiting.length === 1 ? `${path}?alert=${first.id}` : path}>Open</Button>
        </Stack>
      }
    >
      {waiting.length === 1 ? `${str(first.values.name)} needs urgent help.` : `${waiting.length} people need urgent help.`}
    </Alert>
  );
}

export function SosAlerts({ title }: Readonly<{ title: string }>) {
  const [open, setOpen] = useParam('alert');
  if (open) return <AlertPage key={open} id={open} onBack={() => setOpen(null)} />;
  return <AlertQueue title={title} onOpen={setOpen} />;
}

const SHOWN = ['alertNo', 'name', 'phone', 'message', 'status', 'acknowledgedBy', 'createdAt'];
const CELLS: Cells = {
  status: (a) => <Chip value={a.values.status} />,
  acknowledgedBy: (a) => str(a.values.acknowledgedBy) || 'Nobody yet',
};

function AlertQueue({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const [logging, setLogging] = useState(false);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Calls for help that cannot wait. Take one, and the person is told that you are on it."
        actions={<Button variant="contained" color="inherit" onClick={() => setLogging(true)}>Log an alert</Button>}
      />
      <QueueTable
        module="sos-alerts"
        ariaLabel="Urgent alerts"
        shown={SHOWN}
        cells={CELLS}
        createdLabel="Raised"
        statuses={STATUSES}
        onOpen={onOpen}
        emptyText="No urgent alerts. Good."
        searchPlaceholder="Name, phone or alert number"
      />
      {logging && <LogDialog onClose={() => setLogging(false)} onDone={(id) => { setLogging(false); onOpen(id); }} />}
    </Stack>
  );
}

function LogDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(loggedAlertSchema, {
    defaultValues: { name: '', phone: '', email: '', message: '', place: '', photos: [] as FileValue[] },
    onSubmit: async (values) => onDone((await raiseAlert(org.slug, values)).alert.id),
  });
  return (
    <FormDialog form={form} title="Log an urgent alert" description="For someone who called or wrote elsewhere. It rings for the whole team." submitLabel="Raise the alert" danger onClose={onClose}>
      <CallerFields />
      <FormText name="message" label="What happened" size="small" multiline minRows={3} />
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="place" label="Where they are" size="small" />
          <AttachPhotos />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

/** The place in words and, when the device told us, on a map. */
function Where({ values }: Readonly<{ values: Record<string, unknown> }>) {
  const lat = num(values.latitude);
  const lng = num(values.longitude);
  const place = str(values.place);
  if (lat === null || lng === null) return <>{place || 'Not known'}</>;
  return (
    <>
      {place && `${place} · `}
      <Link href={`https://www.openstreetmap.org/?mlat=${lat}&mlon=${lng}#map=17/${lat}/${lng}`} target="_blank" rel="noreferrer">Show on a map</Link>
    </>
  );
}

function AlertPage({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org } = usePortal();
  const loaded = useApi<PortalRecord>(recordApi(org.slug, 'sos-alerts', id));
  const [fresh, setFresh] = useState<PortalRecord | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [resolving, setResolving] = useState(false);
  useLiveReload(['sos-alerts'], loaded.reload, (e) => e.id === id);
  useEffect(() => setFresh(null), [loaded.data]);
  const alert = fresh ?? loaded.data;
  if (!alert) return loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />;
  const v = alert.values;
  const status = str(v.status);
  const photos = filesOf(v.photos);
  const time = (key: string) => (str(v[key]) ? formatDateTime(str(v[key])) : '—');

  const act = async (run: () => Promise<{ alert: PortalRecord }>) => {
    setProblem(null);
    setBusy(true);
    try {
      setFresh((await run()).alert);
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Stack spacing={2}>
      <Box><Button size="small" onClick={onBack}>← All urgent alerts</Button></Box>
      <SectionHeader
        title={`${str(v.alertNo) || 'Alert'} · ${str(v.name)}`}
        description={str(v.message) || 'No message.'}
        actions={
          <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
            <Chip value={status} />
            {status === 'open' && <Button variant="contained" color="error" disabled={busy} onClick={() => void act(() => takeAlert(org.slug, id))}>Take it</Button>}
            {status !== 'resolved' && <Button color="inherit" disabled={busy} onClick={() => setResolving(true)}>Resolve</Button>}
            {str(v.ticket)
              ? <Button color="inherit" component={RouterLink} to={`${sectionPath(org.slug, 'tickets')}?ticket=${str(v.ticket)}`}>Open the ticket</Button>
              : <Button color="inherit" disabled={busy} onClick={() => void act(() => alertToTicket(org.slug, id))}>Make a ticket</Button>}
          </Stack>
        }
      />
      {problem && <Alert severity="error">{problem}</Alert>}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, alignItems: 'start' }}>
        <Card title="The person">
          <KeyValues
            columns={1}
            items={[
              ['Phone', str(v.phone) ? <Link key="tel" href={`tel:${str(v.phone).replace(/[^\d+]/g, '')}`}>{str(v.phone)}</Link> : '—'],
              ['Email', str(v.email) ? <Link key="mail" href={`mailto:${str(v.email)}`}>{str(v.email)}</Link> : '—'],
              ['Where', <Where key="where" values={v} />],
              ['Came from', labelOf(CAME_FROM, v.cameFrom)],
              ['Raised', formatDateTime(alert.createdAt)],
            ]}
          />
        </Card>
        {photos.length > 0 && <Card title="Pictures"><Files files={photos} /></Card>}
        <Card title="What we did">
          <KeyValues
            columns={1}
            items={[
              ['Taken by', str(v.acknowledgedBy) || 'Nobody yet'],
              ['Taken at', time('acknowledgedAt')],
              ['Resolved by', str(v.resolvedBy) || '—'],
              ['Resolved at', time('resolvedAt')],
              ['How it ended', str(v.resolution) || '—'],
            ]}
          />
        </Card>
        <CustomerCard email={str(v.email)} phone={str(v.phone)} ticket={id} />
      </Box>
      {resolving && (
        <ResolveDialog
          onClose={() => setResolving(false)}
          onSubmit={async (how) => {
            setFresh((await resolveAlert(org.slug, id, how)).alert);
            setResolving(false);
          }}
        />
      )}
    </Stack>
  );
}

function ResolveDialog({ onClose, onSubmit }: Readonly<{ onClose: () => void; onSubmit: (how: string) => Promise<void> }>) {
  const form = useSchemaForm(resolutionSchema, { defaultValues: { resolution: '' }, onSubmit: (values) => onSubmit(values.resolution) });
  return (
    <FormDialog form={form} title="Resolve the alert" submitLabel="Resolve" onClose={onClose}>
      <FormText name="resolution" label="How it ended" size="small" multiline minRows={3} hint="The team reads this later." />
    </FormDialog>
  );
}
