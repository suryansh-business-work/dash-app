/** Contact submissions: what visitors sent through the site's forms, who answers each one, and where it stands. */
import {
  type ColumnFilter, type DataColumn, fileUrl, type FileValue, FormDialog, FormSelect, FormStaff, FormText, KeyValues, ModuleDataTable, recordApi, request, rules, SectionHeader, sectionPath,
  StatusChip, type Tone, useApi, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useRef, useState } from 'react';
import { dropAt, heldPath, put, siteApi, txt, type HeldFile, type HeldFiles, type Rec, type SubmissionLink } from '../api.ts';
import { Choice, choices, day, Loaded, useAct, useParam, useSite } from '../common.tsx';
import { Answer } from './Answer.tsx';

export const SUBMISSION_STATUS: ReadonlyArray<readonly [string, string]> = [['new', 'New'], ['in-progress', 'In progress'], ['resolved', 'Resolved'], ['archived', 'Archived'], ['spam', 'Spam']];
const ANSWER = y.object({ status: rules.textOrNull(), assignee: rules.textOrNull(), note: rules.textOrNull(10_000) });
export const FORM_TYPES: ReadonlyArray<readonly [string, string]> = [['contact', 'Contact'], ['demo', 'Demo request'], ['quote', 'Quote request'], ['careers', 'Careers'], ['newsletter', 'Newsletter'], ['other', 'Other']];
const TONES: Record<string, Tone> = { new: 'info', 'in-progress': 'warn', resolved: 'good', archived: 'neutral', spam: 'bad' };
const name = (options: ReadonlyArray<readonly [string, string]>, v: string) => options.find(([k]) => k === v)?.[1] ?? v;

/** The table's columns: who it is from with their email, when it came, and a coloured status. */
const shape = (columns: DataColumn<Rec>[]): DataColumn<Rec>[] => [
  ...columns.filter((c) => c.field !== 'updatedAt').map((c) => {
    if (c.field === 'name') return { ...c, header: 'From', render: (s: Rec) => <><Typography variant="body2" sx={{ fontWeight: 600 }}>{txt(s, 'name')}</Typography><Typography variant="caption" color="text.secondary">{txt(s, 'email')}</Typography></> };
    if (c.field === 'status') return { ...c, filterable: false, render: (s: Rec) => <StatusChip label={name(SUBMISSION_STATUS, txt(s, 'status'))} tone={TONES[txt(s, 'status')] ?? 'neutral'} /> };
    if (c.field === 'email') return { ...c, hidden: true }; // Under the name already.
    return c.field === 'formType' ? { ...c, filterable: false, render: (s: Rec) => name(FORM_TYPES, txt(s, 'formType')) } : c;
  }),
  { field: 'createdAt', header: 'Received', type: 'datetime', filterable: false, render: (s) => day(s.createdAt) },
];

export function Submissions({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'submissions')!;
  const [status, setStatus] = useState('');
  const [formType, setFormType] = useState('');
  const [open, setOpen] = useParam('submission');
  const refetch = useRef<(() => void) | null>(null);
  const filters = useMemo<ColumnFilter[]>(
    () => Object.entries({ status, formType }).filter(([, value]) => value).map(([field, value]) => ({ field, op: 'eq', value })),
    [status, formType],
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Messages from the website's forms. Contact, demo and quote requests also reach the CRM." />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <div style={{ flex: '0 1 200px' }}><Choice label="Form" value={formType} onChange={setFormType} options={FORM_TYPES} allowEmpty="All forms" /></div>
        <div style={{ flex: '0 1 200px' }}><Choice label="Status" value={status} onChange={setStatus} options={SUBMISSION_STATUS} allowEmpty="All" /></div>
      </Stack>
      <ModuleDataTable module={module} tableId="website-submissions" columns={shape} defaultSort={{ field: 'createdAt', dir: 'desc' }} externalFilters={filters} refetchRef={refetch} onRowClick={(s) => setOpen(s.id)}
        emptyText={filters.length ? 'Nothing matches these filters.' : 'No submissions yet.'} searchPlaceholder="Search submissions" />
      {open && <SubmissionDialog key={open} id={open} onClose={() => setOpen(null)} onChanged={() => { setOpen(null); refetch.current!(); }} />}
    </Stack>
  );
}

function SubmissionDialog({ id, onClose, onChanged }: Readonly<{ id: string; onClose: () => void; onChanged: () => void }>) {
  const { org } = useSite();
  const act = useAct();
  const state = useApi<Rec>(recordApi(org, 'submissions', id));
  // What was changed here; the rest shows as it is saved.
  const s = state.data;
  const form = useSchemaForm(ANSWER, {
    defaultValues: { status: '', assignee: '', note: '' },
    values: s ? { status: txt(s, 'status'), assignee: txt(s, 'assignee'), note: txt(s, 'note') } : undefined,
    onSubmit: async (values) => {
      const kept = s!; // Save is off until it is loaded and changed.
      const changed = Object.fromEntries(Object.entries(values).filter(([key, value]) => value !== (kept.values[key] ?? null)));
      await put(org, `submissions/${encodeURIComponent(kept.id)}`, { values: changed, version: kept.version });
      onChanged();
    },
  });
  const files = Array.isArray(s?.values.attachments) ? (s.values.attachments as FileValue[]) : [];
  const remove = async (gone: Rec) => {
    const ask = { title: 'Delete this submission?', message: `The message from ${txt(gone, 'name')} and its files are deleted.`, confirmLabel: 'Delete', destructive: true };
    if (await act(() => dropAt(org, 'submissions', gone), { ask, done: 'Submission deleted' })) onChanged();
  };
  return (
    <FormDialog title={s ? txt(s, 'subject') || `${name(FORM_TYPES, txt(s, 'formType'))} from ${txt(s, 'name')}` : 'Submission'} description={s && `Received ${day(s.createdAt)}`} onClose={onClose}
      disabled={!form.changed} form={form}>
      <Loaded state={state}>
        {(sub) => (
          <>
            <KeyValues items={[
              ['Name', txt(sub, 'name')],
              ['Email', <Link key="e" href={`mailto:${txt(sub, 'email')}`}>{txt(sub, 'email')}</Link>],
              ['Phone', txt(sub, 'phone') || '—'],
              ['Company', txt(sub, 'company') || '—'],
              ['Sent from', txt(sub, 'pageUrl') || '—'],
            ]} />
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{txt(sub, 'message') || 'No message.'}</Typography>
            {files.length > 0 && (
              <Stack spacing={0.5}>
                <Typography variant="subtitle2" component="h3">Attachments</Typography>
                {files.map((f) => <Link key={f.id} href={fileUrl(org, f.id)} target="_blank" rel="noopener noreferrer">{f.name}</Link>)}
              </Stack>
            )}
            <Answer submission={sub} onSent={onChanged} />
            <Became submission={sub.id} />
            <Held submission={sub.id} />
            <FormSelect name="status" label="Status" options={choices(SUBMISSION_STATUS)} />
            <FormStaff name="assignee" label="Who answers it" />
            <FormText name="note" label="Note" hint="Only your team sees this" multiline minRows={2} />
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
              <Button variant="outlined" href={`mailto:${txt(sub, 'email')}?subject=${encodeURIComponent(`Re: ${txt(sub, 'subject') || 'your message'}`)}`}>Reply by email</Button>
              <Button color="error" onClick={() => void remove(sub)}>Delete</Button>
            </Stack>
          </>
        )}
      </Loaded>
    </FormDialog>
  );
}

const MADE = { 'support.tickets': ['support', 'Ticket', (id: string) => `tickets?ticket=${encodeURIComponent(id)}`], 'crm.leads': ['crm', 'Lead', (id: string) => `leads/${encodeURIComponent(id)}`] } as const;

/** The ticket and the lead other portals made of it, for people who can open them. */
function Became({ submission }: Readonly<{ submission: string }>) {
  const { org, session } = usePortal();
  const state = useApi<{ items: SubmissionLink[] }>(siteApi(org.slug, `submissions/${encodeURIComponent(submission)}/links`));
  if (!state.data?.items.length) return null;
  return (
    <Stack spacing={0.5} component="section" aria-label="What became of it">
      <Typography variant="subtitle2" component="h3">What became of it</Typography>
      {state.data.items.map((l) => {
        const [portal, kind, path] = MADE[l.kind];
        const app = session.apps.find((a) => a.id === portal && org.portals.includes(a.id));
        const words = `${kind}: ${l.title}`;
        return (
          <Stack key={l.kind + l.id} direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
            {app ? <Link href={`${app.url.replace(/\/+$/, '')}${sectionPath(org.slug, 'overview')}/${path(l.id)}`} target="_blank" rel="noopener">{words}</Link> : <Typography variant="body2">{words}</Typography>}
            <StatusChip label={l.state.replaceAll('-', ' ')} tone="neutral" />
          </Stack>
        );
      })}
    </Stack>
  );
}

const size = (bytes: number) => (bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`);

/** Files that came with it and were held back: not a picture, a PDF or a plain office file. */
function Held({ submission }: Readonly<{ submission: string }>) {
  const { org } = useSite();
  const act = useAct();
  const state = useApi<HeldFiles>(siteApi(org, `submissions/${encodeURIComponent(submission)}/held`));
  if (!state.data?.files.length) return null;
  const { files, canOpen } = state.data;
  const remove = async (f: HeldFile) => {
    const ask = { title: `Delete ${f.name}?`, confirmLabel: 'Delete', destructive: true };
    if (await act(() => request(heldPath(org, submission, f.id), { method: 'DELETE' }), { ask, done: `${f.name} is deleted` })) state.reload();
  };
  return (
    <Stack spacing={0.5} component="section" aria-label="Files held back">
      <Typography variant="subtitle2" component="h3">Files held back</Typography>
      <Typography variant="body2" color="text.secondary">{canOpen ? 'These files can harm your computer. Open one only when you know who sent it and you expected it.' : 'These files may not be safe. Only an owner or admin can download them.'}</Typography>
      {files.map((f) => (
        <Stack key={f.id} direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
          <Typography variant="body2" sx={{ flex: '1 1 160px', minWidth: 0, overflowWrap: 'anywhere' }}>{f.name} ({size(f.size)}). {f.reason}. Deleted on {day(f.deletedOn)}.</Typography>
          {canOpen && <Button size="small" href={heldPath(org, submission, f.id)} download aria-label={`Download ${f.name}`}>Download</Button>}
          {canOpen && <Button size="small" color="error" onClick={() => void remove(f)} aria-label={`Delete ${f.name}`}>Delete</Button>}
        </Stack>
      ))}
    </Stack>
  );
}
