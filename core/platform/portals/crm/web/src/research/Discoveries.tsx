/**
 * Discoveries: the last 20 discoveries, refreshed every 10 seconds while one runs, each with its progress,
 * stats, request, plan and failures, and the dialog that starts one.
 */
import {
  formatDateTime, FormAutocomplete, FormCheckboxes, FormDialog, FormNumber, FormSelect, FormSwitch, FormText, type Job, StatusChip, type Tone, usePolling, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Accordion from '@mui/material/Accordion';
import AccordionDetails from '@mui/material/AccordionDetails';
import AccordionSummary from '@mui/material/AccordionSummary';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import CardContent from '@mui/material/CardContent';
import Chip from '@mui/material/Chip';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { useOfferedLeadTypes } from '../common.tsx';
import { discoverySchema } from '../schemas.ts';
import { cancelDiscovery, discoveryError, listDiscoveries, retryDiscovery, startDiscovery, type DiscoveryList, type DiscoveryParams } from './api.ts';

const JOB_STATUS: Record<string, { label: string; tone: Tone }> = {
  running: { label: 'Running', tone: 'info' },
  completed: { label: 'Completed', tone: 'good' },
  failed: { label: 'Failed', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'neutral' },
};
export const SOURCE_NAMES: Record<string, string> = { maps: 'Maps search', social: 'Social profiles' };

/** The fields of a discovery, for starting one and for repeating one. */
export function DiscoveryFields({ data, leadType }: Readonly<{ data: DiscoveryList; leadType: string }>) {
  const types = useOfferedLeadTypes();
  const defaults = data.defaults[leadType] ?? [];
  return (
    <>
      <FormSelect name="leadType" label="Lead type" options={types} />
      <FormAutocomplete name="city" label="City" required freeSolo options={data.cities.map((c) => ({ value: c, label: c }))} hint="Cities already in your leads are suggested" />
      <FormNumber name="targetCount" label="How many leads" required hint="1 to 100" />
      <MoreFields title={t('Search details')}>
        <Stack spacing={2.5}>
          <FormText name="area" label="Area or locality" />
          <FormText name="category" label="Category" hint="What kind of business, e.g. cafe" />
          <FormText name="keywords" label="Keywords" hint="More words to search for, separated by commas" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormNumber name="minScore" label="Minimum score" hint="Optional; else only qualified ones count" />
          <FormCheckboxes
            name="sources" label="Where to look" options={Object.entries(SOURCE_NAMES).map(([value, label]) => ({ value, label }))}
            hint={`None ticked: this lead type's default (${defaults.map((d) => SOURCE_NAMES[d] ?? d).join(' and ') || 'social profiles'}).`}
          />
          <FormSwitch name="aiEvidence" label="Read evidence with AI (quotes kept only when they are on the page)" />
        </Stack>
      </MoreFields>
    </>
  );
}

/** What a new discovery starts from. */
export const discoveryDefaults = (leadType: string) => ({ leadType, city: '', area: '', category: '', keywords: '', targetCount: '20', minScore: '', sources: [] as string[], aiEvidence: true });

export function DiscoveryDialog({ org, data, onClose, onStarted }: Readonly<{ org: string; data: DiscoveryList; onClose: () => void; onStarted: (job: Job) => void }>) {
  const types = useOfferedLeadTypes();
  const form = useSchemaForm(discoverySchema, {
    defaultValues: discoveryDefaults(types[0]?.value ?? ''),
    onSubmit: async (body) => {
      const r = await startDiscovery(org, body).catch((e: unknown) => {
        throw new Error(discoveryError(e));
      });
      onStarted(r.job);
    },
  });
  return (
    <FormDialog
      title="Discover leads"
      description="Searches maps and social profiles for this kind of lead and queues what it finds for review."
      submitLabel="Start discovery"
      busyLabel="Starting…"
      form={form}
      onClose={onClose}
    >
      <DiscoveryFields data={data} leadType={form.watch('leadType')} />
    </FormDialog>
  );
}

const STATS: Array<[string, string]> = [['found', 'Found'], ['saved', 'Queued'], ['qualifying', 'Qualifying'], ['duplicates', 'Duplicates'], ['alreadyQueued', 'Already queued'], ['refused', 'Refused']];

export function DiscoveryJobCard({ job, onShow, onCancel, onRetry }: Readonly<{ job: Job; onShow: () => void; onCancel: () => Promise<void>; onRetry: () => Promise<void> }>) {
  const [error, setError] = useState('');
  const p = (job.params ?? {}) as Partial<DiscoveryParams>;
  const r = p.request;
  const status = JOB_STATUS[job.status] ?? { label: job.status, tone: 'neutral' as Tone };
  const st = job.stats ?? {};
  const percent = job.total > 0 ? Math.min(100, (job.succeeded / job.total) * 100) : 0;
  const act = (fn: () => Promise<void>) => () => fn().catch((e: unknown) => setError(discoveryError(e)));
  return (
    <Card variant="outlined" aria-label={job.label}>
      <CardContent>
        <Stack spacing={1}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
            <Typography variant="subtitle1" sx={{ flexGrow: 1 }}>{job.label}</Typography>
            <StatusChip label={status.label} tone={status.tone} />
          </Stack>
          <Typography variant="caption" color="text.secondary">
            {`Lead discovery · started ${formatDateTime(job.createdAt)}${job.finishedAt ? ` · finished ${formatDateTime(job.finishedAt)}` : ''}`}
          </Typography>
          <Typography variant="body2">{`${job.succeeded} of ${job.total} qualifying leads found`}</Typography>
          <LinearProgress variant="determinate" value={percent} aria-label="Progress" />
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
            {STATS.map(([k, label]) => <Chip key={k} size="small" variant="outlined" label={`${label}: ${st[k] ?? 0}`} />)}
            <Chip size="small" variant="outlined" label={`Searches: ${st.searchesRun ?? 0} of ${st.searchesTotal ?? p.searches?.length ?? 0}`} />
          </Stack>
          {r && (
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }} aria-label="Request">
              <Chip size="small" label={[r.area, r.city].filter(Boolean).join(', ')} />
              {r.category && <Chip size="small" label={r.category} />}
              {r.keywords && <Chip size="small" label={`Keywords: ${r.keywords}`} />}
              {r.minScore != null && <Chip size="small" label={`Score ${r.minScore}+`} />}
              {(p.sources ?? []).map((s) => <Chip key={s} size="small" label={SOURCE_NAMES[s] ?? s} />)}
            </Stack>
          )}
          {p.planNote && <Typography variant="body2" color="text.secondary">{p.planNote}</Typography>}
          {p.queries && p.queries.length > 0 && (
            <Accordion disableGutters variant="outlined">
              <AccordionSummary>{`${p.queries.length} planned searches`}</AccordionSummary>
              <AccordionDetails>{p.queries.map((q) => <Typography key={q} variant="body2">{q}</Typography>)}</AccordionDetails>
            </Accordion>
          )}
          {job.errorMessage && <Alert severity={job.status === 'failed' ? 'error' : 'info'}>{job.errorMessage}</Alert>}
          {job.failures.length > 0 && (
            <Alert severity="warning">
              {`${job.failed} searches failed`}
              {job.failures.map((f) => <div key={f.id}>{`${f.id}: ${f.message}`}</div>)}
            </Alert>
          )}
          {error && <Alert severity="error">{error}</Alert>}
          <Stack direction="row" spacing={1}>
            <Button size="small" onClick={onShow}>Show candidates</Button>
            {job.status === 'running'
              ? <Button size="small" color="error" onClick={act(onCancel)}>Cancel</Button>
              : <Button size="small" onClick={act(onRetry)}>Run again</Button>}
          </Stack>
        </Stack>
      </CardContent>
    </Card>
  );
}

export function DiscoveriesPanel({ org, onShow, onLoaded }: Readonly<{ org: string; onShow: (job: string) => void; onLoaded?: (d: DiscoveryList) => void }>) {
  const [data, setData] = useState<DiscoveryList | null>(null);
  const [error, setError] = useState('');
  const [open, setOpen] = useState(false);
  const load = useCallback(() => listDiscoveries(org).then((d) => {
    setData(d);
    onLoaded?.(d);
  }, (e: unknown) => setError(discoveryError(e))), [org, onLoaded]);
  useEffect(() => {
    void load();
  }, [load]);
  usePolling(() => load(), { intervalMs: 10_000, enabled: Boolean(data?.jobs.some((j) => j.status === 'running')) });
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>
          A discovery searches the web for one kind of lead in a city and queues what it finds. Candidates are only added to the CRM when someone approves them.
        </Typography>
        <Button variant="contained" disabled={!data} onClick={() => setOpen(true)}>Discover leads</Button>
      </Stack>
      {data && !data.configured && (
        <Alert severity="warning">
          Lead discovery is not set up: an admin needs to connect a web search provider in Integrations.
        </Alert>
      )}
      {error && <Alert severity="error">{error}</Alert>}
      {data && data.jobs.length === 0 && <Typography color="text.secondary">No discoveries yet. Start one to fill the review queue.</Typography>}
      {data?.jobs.map((j) => (
        <DiscoveryJobCard
          key={j.id}
          job={j}
          onShow={() => onShow(j.id)}
          onCancel={async () => { await cancelDiscovery(org, j.id); await load(); }}
          onRetry={async () => { await retryDiscovery(org, j.id); await load(); }}
        />
      ))}
      {open && data && (
        <DiscoveryDialog
          org={org}
          data={data}
          onClose={() => setOpen(false)}
          onStarted={() => { setOpen(false); void load(); }}
        />
      )}
    </Stack>
  );
}
