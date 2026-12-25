/** Outreach sequences: the steps, switching them on, enrolling contacts, and the DMs to send by hand. */
import {
  canManage, Card, FormDialog, FormField, FormNumber, FormRows, FormSelect, FormSwitch, FormText, listQuery, moduleApi, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, withQuery,
  type PortalRecord, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  createRecord, enroll, num, sequencesPath, str, switchSequence, tzOffset, updateRecord,
  type EnrollInput, type EnrollResult, type Page, type SequenceOverview, type Step,
} from './api.ts';
import { choices, Empty, HOURS, Loading, Problem, RecordSelect, Status, useRun } from './common.tsx';
import { DraftStep } from './DraftStep.tsx';
import { enrollSchema, MAX_STEPS, sequenceSchema } from './schemas.ts';
import { OpenTasks } from './Tasks.tsx';
import { TemplateField } from './WhatsApp.tsx';

const STEP_KINDS: Array<[Step['kind'], string]> = [['email', 'Email'], ['whatsapp', 'WhatsApp'], ['task', 'DM by hand'], ['wait', 'Wait']];
const STAGES: Array<[string, string]> = [['new', 'New'], ['contacted', 'Contacted'], ['replied', 'Replied'], ['qualified', 'Qualified']];

export function parseSteps(raw: unknown): Step[] {
  if (typeof raw !== 'string' || !raw.trim()) return [];
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? (v as Step[]) : [];
  } catch {
    return [];
  }
}

export function stepSummary(s: Step): string {
  switch (s.kind) {
    case 'email': return `Email: ${s.subject ?? ''}`;
    case 'whatsapp': return `WhatsApp: ${s.template ?? ''}`;
    case 'task': return 'DM by hand';
    default: return `Wait ${s.waitDays ?? 0} day${s.waitDays === 1 ? '' : 's'}`;
  }
}

export function Sequences({ title }: Readonly<{ title: string }>) {
  const [tab, setTab] = useState<'sequences' | 'dms'>('sequences');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Sends go out every few minutes within each sequence's daily limit, never in its quiet hours." />
      <Tabs value={tab} onChange={(_, v: 'sequences' | 'dms') => setTab(v)} aria-label="Outreach">
        <Tab value="sequences" label="Sequences" />
        <Tab value="dms" label="DM tasks" />
      </Tabs>
      {tab === 'sequences' ? <SequenceList /> : (
        <Stack spacing={2}>
          <Typography variant="body2" color="text.secondary">Send each DM from the account yourself, then mark it done. The sequence moves on once it is done.</Typography>
          <OpenTasks filters={{ kind: 'dm', status: 'open' }} empty="No DMs to send right now." />
        </Stack>
      )}
    </Stack>
  );
}

function SequenceList() {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const seqs = useApi<Page>(withQuery(moduleApi(org.slug, 'sequences'), listQuery({ pageSize: 100 })));
  const overview = useApi<SequenceOverview>(`${sequencesPath(org.slug)}/overview`);
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [enrolling, setEnrolling] = useState<PortalRecord | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const reload = () => {
    seqs.reload();
    overview.reload();
  };

  if (seqs.loading && !seqs.data) return <Loading />;
  if (seqs.error && !seqs.data) return <Problem error={seqs.error} retry={seqs.reload} />;
  const items = seqs.data?.items ?? [];
  return (
    <Stack spacing={2}>
      {manager && <div><Button variant="contained" onClick={() => setEditing('new')}>New sequence</Button></div>}
      {problem && <Alert severity="error" onClose={() => setProblem(null)}>{problem}</Alert>}
      {items.length === 0 && <Empty>No sequences yet. Create one to start reaching your contacts.</Empty>}
      {items.map((s) => {
        const v = s.values;
        const o = overview.data?.items.find((x) => x.id === s.id);
        const steps = parseSteps(v.steps);
        return (
          <Card
            key={s.id}
            title={str(v.name)}
            action={manager ? (
              <FormControlLabel
                control={<Switch checked={v.active === true} onChange={(e) => switchSequence(org.slug, s.id, e.target.checked).then(reload, (err: Error) => setProblem(err.message))} />}
                label={v.active === true ? 'On' : 'Off'}
              />
            ) : <StatusChip label={v.active === true ? 'On' : 'Off'} tone={v.active === true ? 'good' : 'neutral'} />}
          >
            <Stack spacing={1}>
              {str(v.description) && <Typography variant="body2">{str(v.description)}</Typography>}
              <Typography variant="caption" color="text.secondary">
                {steps.length} step{steps.length === 1 ? '' : 's'} · {o?.sentToday ?? 0} of {num(v.dailyLimit) ?? 50} sends today · quiet {num(v.quietStart) ?? 21}:00 to {num(v.quietEnd) ?? 9}:00
              </Typography>
              <Typography variant="body2">{steps.map(stepSummary).join(' → ')}</Typography>
              {o && Object.keys(o.counts).length > 0 && (
                <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
                  {Object.entries(o.counts).map(([k, n]) => <Stack key={k} direction="row" spacing={0.5} sx={{ alignItems: 'center' }}><Status value={k} /><Typography variant="caption">{n}</Typography></Stack>)}
                </Stack>
              )}
              {manager && (
                <Stack direction="row" spacing={1}>
                  <Button size="small" onClick={() => setEditing(s)}>Edit</Button>
                  <Button size="small" onClick={() => setEnrolling(s)}>Enroll contacts</Button>
                </Stack>
              )}
            </Stack>
          </Card>
        );
      })}
      {editing && (
        <SequenceDialog
          sequence={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
      {enrolling && <EnrollDialog sequence={enrolling} onClose={() => setEnrolling(null)} onDone={reload} />}
    </Stack>
  );
}

const blank = (kind: string) =>
  ({ email: { kind, subject: '', body: '' }, whatsapp: { kind, template: '', params: '' }, task: { kind, body: '' }, wait: { kind, waitDays: '2' } })[kind]!;
/** A saved step as the form holds it: values as lines, days as text. */
const typedStep = ({ params, waitDays, ...s }: Step) => ({ ...blank(s.kind), ...s, ...(params && { params: params.join('\n') }), ...(s.kind === 'wait' && { waitDays: String(waitDays ?? '') }) });
type TypedStep = { kind: Step['kind']; subject?: string; body?: string; params?: string };

export function SequenceDialog({ sequence, onClose, onDone }: Readonly<{ sequence: PortalRecord | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const v = sequence?.values ?? {};
  const form = useSchemaForm(sequenceSchema, {
    defaultValues: {
      name: str(v.name), description: str(v.description), steps: parseSteps(v.steps).map(typedStep), dailyLimit: String(num(v.dailyLimit) ?? 50),
      quietStart: String(num(v.quietStart) ?? 21), quietEnd: String(num(v.quietEnd) ?? 9), stopOnReply: v.stopOnReply !== false,
    },
    onSubmit: async ({ steps: made, ...values }) => {
      const all = { ...values, steps: JSON.stringify(made), utcOffsetMinutes: tzOffset() };
      if (sequence) await updateRecord(org.slug, 'sequences', sequence, all);
      else await createRecord(org.slug, 'sequences', { ...all, active: false });
      onDone();
    },
  });
  const steps = form.watch('steps') as TypedStep[];
  /** What the AI has to know of the steps before this one. */
  const before = (i: number) => steps.slice(0, i).flatMap((s) => (s.body ? [[s.subject, s.body].filter(Boolean).join('\n')] : []));

  return (
    <FormDialog title={sequence ? `Edit ${str(v.name)}` : 'New sequence'} submitLabel={sequence ? 'Save' : 'Create sequence'} maxWidth="md" onClose={onClose} form={form}>
      <FormText name="name" label="Name" />
      <Typography variant="h3" component="h3">Steps</Typography>
      <FormRows name="steps" label="Step" addLabel="Add a step" newRow={() => blank('email')} max={MAX_STEPS} reorderable>
        {(nameOf, i) => {
          const { kind } = steps[i]!;
          const at = `Step ${i + 1}`;
          return (
            <Stack spacing={2}>
              <FormSelect name={nameOf('kind')} label={`${at} kind`} options={choices(STEP_KINDS)} onChange={(next) => form.setValue(`steps.${i}`, blank(next) as never)} sx={{ maxWidth: 240 }} />
              {kind === 'email' && <FormText name={nameOf('subject')} label={`${at} subject`} hint="Use {name} and {company} to fill in the contact." />}
              {(kind === 'email' || kind === 'task') && (
                <>
                  <FormText name={nameOf('body')} label={`${at} message`} multiline minRows={2} />
                  <DraftStep n={i + 1} kind={kind} sequence={form.watch('name')} before={before(i)} onWritten={(w) => form.setValue(`steps.${i}`, { ...steps[i], ...(kind === 'email' ? w : { body: w.body }) } as never, { shouldDirty: true })} />
                </>
              )}
              {kind === 'whatsapp' && (
                <>
                  <FormField<string> name={nameOf('template')}>
                    {({ value, onChange, error }) => <TemplateField label={`${at} template`} value={value} given={steps[i]!.params ? steps[i]!.params.split('\n').length : 0} onChange={onChange} error={error} helperText="Pick an approved WhatsApp template, or type its name." />}
                  </FormField>
                  <FormText name={nameOf('params')} label={`${at} values`} hint="One value per line, in the template's order." multiline minRows={2} />
                </>
              )}
              {kind === 'wait' && <FormNumber name={nameOf('waitDays')} label={`${at} days`} sx={{ maxWidth: 240 }} />}
            </Stack>
          );
        }}
      </FormRows>
      <MoreFields title={t('Sending')}>
        <Stack spacing={2.5}>
          <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' } }}>
            <FormNumber name="dailyLimit" label="Sends a day" />
            <FormSelect name="quietStart" label="Quiet from" options={HOURS} />
            <FormSelect name="quietEnd" label="Quiet until" options={HOURS} />
          </Box>
          <FormSwitch name="stopOnReply" label="Stop when the contact replies" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <FormText name="description" label="Description" />
      </MoreFields>
    </FormDialog>
  );
}

export function EnrollDialog({ sequence, onClose, onDone }: Readonly<{ sequence: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const [preview, setPreview] = useState<number | null>(null);
  const [result, setResult] = useState<EnrollResult | null>(null);
  const [busy, run] = useRun();
  const body = ({ audience, stage, city }: { audience: string; stage: string; city: string }): EnrollInput => (audience ? { audience } : { stage, ...(city.trim() ? { city: city.trim() } : {}) });
  const form = useSchemaForm(enrollSchema, {
    defaultValues: { audience: '', stage: 'new', city: '' },
    onSubmit: async (values) => {
      if (result) return onClose();
      setResult(await enroll(org.slug, sequence.id, body(values)));
      onDone();
    },
  });
  const forget = () => setPreview(null);
  const count = () => run(async () => setPreview((await enroll(org.slug, sequence.id, { ...body(form.getValues()), dryRun: true })).enrolled));
  const byStage = !form.watch('audience');
  return (
    <FormDialog
      title={`Enroll contacts in ${str(sequence.values.name)}`}
      description="Contacts who are converted or lost are never enrolled; contacts already in the sequence stay where they are."
      submitLabel={result ? 'Done' : 'Enroll'}
      busyLabel="Enrolling…"
      onClose={onClose}
      form={form}
    >
      <FormField<string> name="audience">
        {({ value, onChange }) => <RecordSelect module="audiences" label="Audience" none="No audience: pick by stage and city" value={value} onChange={(id) => { onChange(id); forget(); }} helperText="Everyone on the list now." />}
      </FormField>
      {byStage && <FormSelect name="stage" label="Stage" options={choices(STAGES)} onChange={forget} />}
      {byStage && <FormText name="city" label="City (optional)" onChange={forget} />}
      <div><Button disabled={busy} onClick={() => void count()}>Count them</Button></div>
      {preview !== null && <Typography variant="body2">{preview} contact{preview === 1 ? '' : 's'} would be enrolled now.</Typography>}
      {result && <Alert severity="success">{result.enrolled} enrolled, {result.already} already in the sequence, {result.skipped} not taken.</Alert>}
    </FormDialog>
  );
}
