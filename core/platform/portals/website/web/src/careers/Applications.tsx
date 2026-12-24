/** Job applications: totals, a list to search and filter by job and status, and one application with its resume. */
import {
  type BulkAction, type ColumnFilter, type DataColumn, fileUrl, type FileValue, FormDialog, FormSelect, FormSwitch, FormText, KeyValues, ModuleDataTable, recordApi, rules,
  SectionHeader, Stat, StatusChip, type TableSelection, type Tone, useApi, usePortal, useSchemaForm, withQuery, y,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useRef, useState } from 'react';
import { dropAt, post, siteApi, txt, type ApplicationTotals, type JobList, type Rec } from '../api.ts';
import { Choice, choices, day, Loaded, useAct, useParam, useSite } from '../common.tsx';

export const APPLICATION_STATUS: ReadonlyArray<readonly [string, string]> = [['new', 'New'], ['shortlisted', 'Shortlisted'], ['rejected', 'Rejected'], ['hired', 'Hired']];
const ANSWER = y.object({ status: y.string(), tell: y.boolean(), message: rules.text(4000) });
const TONES: Record<string, Tone> = { new: 'info', shortlisted: 'warn', rejected: 'bad', hired: 'good' };
const statusLabel = (s: string) => APPLICATION_STATUS.find(([k]) => k === s)?.[1] ?? s;

/** The table's columns: the applicant with their email, the job, when it came, and a coloured status. */
const shape = (columns: DataColumn<Rec>[]): DataColumn<Rec>[] => [
  ...columns.filter((c) => c.field !== 'updatedAt' && c.field !== 'job').map((c) => {
    if (c.field === 'name') return { ...c, header: 'Applicant', render: (a: Rec) => <><Typography variant="body2" sx={{ fontWeight: 600 }}>{txt(a, 'name')}</Typography><Typography variant="caption" color="text.secondary">{txt(a, 'email')}</Typography></> };
    if (c.field === 'email') return { ...c, hidden: true }; // Under the name already.
    if (c.field === 'role') return { ...c, render: (a: Rec) => a.refs?.job?.title ?? txt(a, 'role') };
    return c.field === 'status' ? { ...c, filterable: false, render: (a: Rec) => <StatusChip label={statusLabel(txt(a, 'status'))} tone={TONES[txt(a, 'status')] ?? 'neutral'} /> } : c;
  }),
  { field: 'createdAt', header: 'Received', type: 'datetime', filterable: false, render: (a) => day(a.createdAt) },
];

/** How many applications there are and where they stand. */
export function Totals({ totals }: Readonly<{ totals: ApplicationTotals }>) {
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'repeat(2, minmax(0, 1fr))', md: 'repeat(5, minmax(0, 1fr))' }, gap: 1 }}>
      <Stat label="Applications" value={totals.applications} hint={`From ${totals.applicants} ${totals.applicants === 1 ? 'person' : 'people'}`} />
      {APPLICATION_STATUS.map(([key, label]) => <Stat key={key} label={label} value={totals.byStatus[key] ?? 0} />)}
    </Box>
  );
}

export function Applications({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const { org } = useSite();
  const module = definition.modules.find((m) => m.id === 'applications')!;
  const [status, setStatus] = useState('');
  const [job, setJob] = useParam('job');
  const [open, setOpen] = useParam('application');
  const refetch = useRef<(() => void) | null>(null);
  const jobs = useApi<JobList>(siteApi(org, 'careers/jobs'));
  const totals = useApi<ApplicationTotals>(siteApi(org, withQuery('careers/applications/totals', job ? `job=${encodeURIComponent(job)}` : '')));
  const filters = useMemo<ColumnFilter[]>(
    () => Object.entries({ status, job: job ?? '' }).filter(([, value]) => value).map(([field, value]) => ({ field, op: 'eq', value })),
    [status, job],
  );
  const changed = () => { refetch.current!(); totals.reload(); };
  const bulkActions: BulkAction<Rec>[] = [{
    id: 'delete', label: 'Delete', scopes: ['rows'], destructive: true,
    confirm: (n) => `Delete ${n} ${n === 1 ? 'application' : 'applications'}? The resumes are deleted too.`,
    run: async (selection) => {
      for (const a of (selection as Extract<TableSelection<Rec>, { kind: 'rows' }>).rows) await dropAt(org, 'careers/applications', a);
      changed();
    },
  }];

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Applications from the careers page. Each new one is also sent to HR's candidates." />
      {totals.data && <Totals totals={totals.data} />}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <div style={{ flex: '0 1 280px' }}><Choice label="Job" value={jobs.data ? job ?? '' : ''} onChange={(v) => setJob(v || null)} options={(jobs.data?.rows ?? []).map((r) => [r.job.id, txt(r.job, 'title')] as const)} allowEmpty="Every job" /></div>
        <div style={{ flex: '0 1 200px' }}><Choice label="Status" value={status} onChange={setStatus} options={APPLICATION_STATUS} allowEmpty="All" /></div>
      </Stack>
      <ModuleDataTable module={module} tableId="website-applications" columns={shape} defaultSort={{ field: 'createdAt', dir: 'desc' }} externalFilters={filters} refetchRef={refetch} bulkActions={bulkActions}
        onRowClick={(a) => setOpen(a.id)} emptyText={filters.length ? 'Nothing matches these filters.' : 'No applications yet.'} searchPlaceholder="Search applications" />
      {open && <ApplicationDialog key={open} id={open} onClose={() => setOpen(null)} onChanged={() => { setOpen(null); changed(); }} />}
    </Stack>
  );
}

function ApplicationDialog({ id, onClose, onChanged }: Readonly<{ id: string; onClose: () => void; onChanged: () => void }>) {
  const { org } = useSite();
  const act = useAct();
  const state = useApi<Rec>(recordApi(org, 'applications', id));
  const a = state.data;
  const form = useSchemaForm(ANSWER, {
    defaultValues: { status: '', tell: false, message: '' },
    values: a ? { status: txt(a, 'status') || 'new', tell: false, message: '' } : undefined,
    onSubmit: async (values) => {
      await post(org, `careers/applications/${encodeURIComponent(id)}/status`, { ...values, version: a!.version }); // Save is off until it is loaded.
      onChanged();
    },
  });
  const [status, tell] = form.watch(['status', 'tell']);
  const link = (href: string, label: string) => (href ? <Link href={href} target="_blank" rel="noopener noreferrer">{label}</Link> : '—');
  const resume = (app: Rec) => {
    const file = app.values.resume as FileValue | null | undefined;
    return file?.id ? link(fileUrl(org, file.id), file.name) : link(txt(app, 'resumeUrl'), 'Open the resume');
  };
  const remove = async (gone: Rec) => {
    const ask = { title: 'Delete this application?', message: `What ${txt(gone, 'name')} sent, with the resume, is deleted.`, confirmLabel: 'Delete', destructive: true };
    if (await act(() => dropAt(org, 'careers/applications', gone), { ask, done: 'Application deleted' })) onChanged();
  };
  return (
    <FormDialog title={a ? txt(a, 'name') : 'Application'} description={a && `Applied for ${a.refs?.job?.title ?? txt(a, 'role')} on ${day(a.createdAt)}`} submitLabel="Save status" onClose={onClose}
      disabled={!a || status === txt(a, 'status')} form={form}>
      <Loaded state={state}>
        {(app) => (
          <>
            <KeyValues items={[
              ['Email', link(`mailto:${txt(app, 'email')}`, txt(app, 'email'))],
              ['Phone', txt(app, 'phone') || '—'],
              ['Resume', resume(app)],
              ['Portfolio', link(txt(app, 'portfolioUrl'), 'Open the portfolio')],
              ['Experience', txt(app, 'experience') || '—'],
              ['Notice period', txt(app, 'noticePeriod') || '—'],
              ['Expected pay', txt(app, 'expectedPay') || '—'],
            ]} />
            {txt(app, 'coverNote') && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{txt(app, 'coverNote')}</Typography>}
            <FormSelect name="status" label="Status" options={choices(APPLICATION_STATUS)} />
            {status !== txt(app, 'status') && <FormSwitch name="tell" label={`Tell ${txt(app, 'name')} by email`} />}
            {tell && <FormText name="message" label="Your words" hint="Leave empty to send our standard text for this status" multiline minRows={4} />}
            <Stack direction="row"><Button color="error" onClick={() => void remove(app)}>Delete</Button></Stack>
          </>
        )}
      </Loaded>
    </FormDialog>
  );
}
