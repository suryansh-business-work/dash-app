/**
 * The note taker of every organization, as dashapp runs it: how the service and its meetings are doing, and the rules
 * no organization can go beyond. The Note Taker itself is in the AI portal.
 */
import { Card, Form, formatDateTime, FormCheckboxes, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, SectionHeader, useApi, usePolling, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import { noteTakerPath, saveSettings, type NoteTaker as Answer, type NoteTakerHealth, type NoteTakerRules } from './api.ts';
import { History, Loading, percent, Problem, Rows, Stats } from './common.tsx';
import { noteTakerSchema } from './schemas.ts';

const ABOUT = 'How the note taker is doing for all organizations together, and what it may use. Only numbers come here: no title, link or word of a meeting.';
const LANGUAGES = [
  { value: '', label: 'Each organization chooses' }, { value: 'auto', label: 'Detect it' }, { value: 'mixed', label: 'Mixed languages' },
  { value: 'hi', label: 'Hindi' }, { value: 'en', label: 'English' },
];
const REASONS: Record<string, string> = {
  WORKER_UNAVAILABLE: 'The recording service was not there for half an hour', NOT_ALLOWED_NOW: 'Not allowed at that time (switched off, paused or too many at once)', START_FAILED: 'It could not be started',
};

export function NoteTaker({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Answer>(noteTakerPath(org.slug));
  usePolling(reload, { intervalMs: 15_000, enabled: Boolean(data) });
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={ABOUT} />
      {data ? <Page data={data} reload={reload} /> : error ? <Problem error={error} retry={reload} /> : <Loading />}
    </Stack>
  );
}

function Page({ data, reload }: Readonly<{ data: Answer; reload: () => void }>) {
  return (
    <>
      <News data={data} />
      {data.health && <Numbers health={data.health} server={data.server} />}
      <RulesForm rules={data.settings} portals={data.portals} onSaved={reload} />
      <Card title="Changes"><History lines={data.history} empty="Nothing was changed yet." /></Card>
    </>
  );
}

/** What stands in its way now, the worst first. */
function News({ data }: Readonly<{ data: Answer }>) {
  const { health, heardAt, fresh, paused, settings } = data;
  return (
    <>
      {settings.off && <Alert severity="warning">The note taker is switched off for everybody. Meetings it is in go on; new ones wait or are turned down.</Alert>}
      {paused && <Alert severity="warning">New meetings are not joined for now. {paused} The ones it is in go on, and joining starts again by itself.</Alert>}
      {!health || !heardAt
        ? <Alert severity="info">The AI portal has not said yet how the note taker is doing. It does so within a minute once both portals run this version.</Alert>
        : !fresh && <Alert severity="error">The AI portal was last heard on {formatDateTime(heardAt)}. What is shown below may be old.</Alert>}
      {health && !health.service.reachable && <Alert severity={health.service.configured ? 'error' : 'info'}>{health.service.why}</Alert>}
    </>
  );
}

function Numbers({ health, server }: Readonly<{ health: NoteTakerHealth; server: Answer['server'] }>) {
  const { service, now, lastDay, failures, costUsd } = health;
  const of = (from: Record<string, number>, ...states: string[]) => states.reduce((n, s) => n + (from[s] ?? 0), 0);
  const all = Object.values(lastDay).reduce((n, v) => n + v, 0);
  const reasons = Object.entries(failures);
  return (
    <>
      <Stats
        items={[
          ['Recording service', service.reachable ? 'Answers' : 'Silent', service.reachable ? `${service.active} of ${service.max} places in use` : undefined],
          ['In a meeting', of(now, 'joining', 'waiting-admission', 'recording'), `${of(now, 'waiting-admission')} waiting to be let in`],
          ['Waiting to join', of(now, 'queued'), `${of(now, 'scheduled')} booked for later`],
          ['Writing notes', of(now, 'processing')],
        ]}
      />
      <Stats
        items={[
          ['Meetings, last 24 hours', all, `${of(lastDay, 'failed')} failed`],
          ['AI cost, last 24 hours', `$${costUsd.toFixed(2)}`],
          ...(server ? [['Processor', percent(server.cpu)], ['Memory', percent(server.memory)], ['Disk', percent(server.disk)]] as Array<[string, string]> : []),
        ]}
      />
      {reasons.length > 0 && (
        <Card title="Why meetings failed, last 24 hours">
          <Rows label="Failures" head={['Reason', 'Meetings']} empty="" rows={reasons.map(([code, n]) => ({ key: code, cells: [REASONS[code] ?? (code.toLowerCase().replaceAll('_', ' ') || 'No reason given'), n] }))} />
        </Card>
      )}
    </>
  );
}

const pair = { direction: { xs: 'column', sm: 'row' }, sx: { gap: 2 } } as const;

function RulesForm({ rules, portals, onSaved }: Readonly<{ rules: NoteTakerRules; portals: Answer['portals']; onSaved: () => void }>) {
  const { org } = usePortal();
  const { off, offPortals, names, ...numbers } = rules;
  const form = useSchemaForm(noteTakerSchema, {
    defaultValues: { ...numbers, on: !off, joins: portals.map((p) => p.id).filter((p) => !offPortals.includes(p)), names: { ai: '', bookings: '', crm: '', employee: '', tech: '', ...names } },
    onSubmit: async ({ on, joins, ...typed }) => {
      await saveSettings(org.slug, 'note-taker', { ...typed, off: !on, offPortals: portals.map((p) => p.id).filter((p) => !joins.includes(p)) });
      notifySuccess('Saved. The AI portal hears it at once.');
      onSaved();
    },
  });
  return (
    <Card title="Rules for every organization">
      <Form form={form} spacing={2}>
        <FormSwitch name="on" label="The note taker may join meetings" />
        <FormCheckboxes name="joins" label="It joins the meetings of" options={portals.map((p) => ({ value: p.id, label: p.name }))} />
        <Stack {...pair} useFlexGap sx={{ gap: 2, flexWrap: 'wrap' }}>
          {portals.map((p) => <FormText key={p.id} name={`names.${p.id}`} label={`Name in meetings of ${p.name}`} hint="An organization's own name for it goes first." sx={{ flex: '1 1 240px' }} />)}
        </Stack>
        <Alert severity="info">0 leaves a number to each organization. The first five are the most anybody gets; the next two and the words below count where an organization chose nothing.</Alert>
        <Stack {...pair}>
          <FormNumber name="maxActive" label="Meetings at once, all organizations" />
          <FormNumber name="maxMinutes" label="Longest meeting, in minutes" />
          <FormNumber name="maxQueue" label="Most meetings waiting, per organization" />
        </Stack>
        <Stack {...pair}>
          <FormNumber name="audioRetentionHours" label="Keep recordings, in hours" />
          <FormNumber name="transcriptRetentionDays" label="Keep the words, in days" />
        </Stack>
        <Stack {...pair}>
          <FormNumber name="segmentSeconds" label="Length of a recorded part, in seconds" />
          <FormNumber name="aloneMinutes" label="Leave when alone for, in minutes" />
        </Stack>
        <Stack {...pair}>
          <FormNumber name="cpuLimit" label="Join none when the processor is at, in %" />
          <FormNumber name="memoryLimit" label="Join none when memory is at, in %" />
          <FormNumber name="diskLimit" label="Join none when the disk is at, in %" />
        </Stack>
        <FormSelect name="defaultLanguage" label="Language people usually speak" options={LANGUAGES} />
        <FormText name="consentMessage" label="What it writes in the meeting chat" hint="Tell people they are recorded. Empty keeps the usual words." multiline minRows={3} />
        <div><FormSubmit>Save</FormSubmit></div>
      </Form>
    </Card>
  );
}
