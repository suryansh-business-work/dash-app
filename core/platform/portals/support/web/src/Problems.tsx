/**
 * Reported problems: what people sent through Report a Problem. The reports as a table, a report taken
 * down for someone (with the categories and minimum length from Settings), and one report's page
 * (`?problem=<id>`): the message, the device it came from, the screenshots, its status and a follow-up ticket.
 */
import {
  Card, errorMessage, fileUrl, formatDateTime, FormDialog, FormSelect, FormText, KeyValues, type PortalRecord, recordApi, SectionHeader, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { openTicket, reportProblem, saveRecord, settingsPath, str, type SupportSettings } from './api.ts';
import { Chip, Empty, filesOf, Loading, Problem, SelectField, useParam } from './common.tsx';
import { QueueTable, type Cells } from './QueueTable.tsx';
import { problemSchema } from './schemas.ts';

export const PROBLEM_STATUSES = [
  { value: 'open', label: 'Open' },
  { value: 'in-review', label: 'In review' },
  { value: 'resolved', label: 'Resolved' },
  { value: 'closed', label: 'Closed' },
];
const PLATFORMS = [
  { value: 'web', label: 'Web' },
  { value: 'ios', label: 'iOS' },
  { value: 'android', label: 'Android' },
  { value: 'email', label: 'Email' },
  { value: 'other', label: 'Other' },
];

export function Problems({ title }: Readonly<{ title: string }>) {
  const [open, setOpen] = useParam('problem');
  if (open) return <ProblemPage id={open} onBack={() => setOpen(null)} />;
  return <ProblemList title={title} onOpen={setOpen} />;
}

const SHOWN = ['reportNo', 'reporter', 'category', 'message', 'platform', 'status', 'createdAt'];
const CELLS: Cells = {
  message: (p) => <Box sx={{ maxWidth: 320, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{str(p.values.message)}</Box>,
  status: (p) => <Chip value={p.values.status} />,
};

function ProblemList({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const [creating, setCreating] = useState(false);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="What people sent through Report a Problem."
        actions={<Button variant="contained" color="inherit" onClick={() => setCreating(true)}>Report a problem</Button>}
      />
      <QueueTable
        module="problems"
        ariaLabel="Reported problems"
        shown={SHOWN}
        cells={CELLS}
        createdLabel="Sent"
        statuses={PROBLEM_STATUSES}
        startStatus="open"
        onOpen={onOpen}
        emptyText="No reports here."
        searchPlaceholder="Reporter, message or report number"
      />
      {creating && <ReportDialog onClose={() => setCreating(false)} onDone={(id) => { setCreating(false); onOpen(id); }} />}
    </Stack>
  );
}

export function ReportDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const settings = useApi<SupportSettings>(settingsPath(org.slug));
  const asked = settings.data?.problem;
  const categories = (asked?.categories ?? []).filter((c) => c.active).map((c) => ({ value: c.key, label: c.label }));
  const form = useSchemaForm(problemSchema(asked?.minLength ?? 10), {
    defaultValues: { reporter: '', email: '', category: '', message: '', platform: 'web' },
    onSubmit: async (values) => onDone((await reportProblem(org.slug, values)).problem.id),
  });
  return (
    <FormDialog form={form} title="Report a problem" description={asked?.question} submitLabel="Send report" disabled={!asked} onClose={onClose}>
      {settings.error && <Alert severity="error">{settings.error.message}</Alert>}
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormText name="reporter" label="Reporter" size="small" />
        <FormText name="email" label="Email" size="small" />
      </Stack>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormSelect name="category" label="Category" size="small" options={categories} />
        <FormSelect name="platform" label="Platform" size="small" options={PLATFORMS} />
      </Stack>
      <FormText name="message" label="What happened" size="small" multiline minRows={4} hint={asked?.hint} />
    </FormDialog>
  );
}

export function ProblemPage({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org } = usePortal();
  const loaded = useApi<PortalRecord>(recordApi(org.slug, 'problems', id));
  const [fresh, setFresh] = useState<PortalRecord | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const p = fresh ?? loaded.data;
  if (!p) return loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />;
  const v = p.values;

  const run = async (work: () => Promise<PortalRecord>) => {
    setProblem(null);
    setBusy(true);
    try {
      setFresh(await work());
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const followUp = () =>
    run(async () => {
      const made = await openTicket(org.slug, {
        subject: `${str(v.reportNo)} ${str(v.category)}`.trim().slice(0, 200) || 'Reported problem',
        customer: str(v.reporter),
        email: str(v.email),
        phone: str(v.phone),
        channel: str(v.platform) === 'email' ? 'email' : 'app',
        category: str(v.category).toLowerCase() === 'bug' ? 'bug' : 'other',
        priority: 'medium',
        description: str(v.message),
        assignee: '',
        attachments: filesOf(v.screenshots),
      });
      return saveRecord(org.slug, 'problems', p, { ticket: made.ticket.id, status: str(v.status) === 'open' ? 'in-review' : str(v.status) });
    });

  const shots = filesOf(v.screenshots);
  return (
    <Stack spacing={2}>
      <Box><Button size="small" onClick={onBack}>← All reports</Button></Box>
      <SectionHeader
        title={`${str(v.reportNo) || 'Report'} · ${str(v.category) || 'Problem'}`}
        description={`From ${str(v.reporter)} on ${formatDateTime(p.createdAt)}`}
        actions={!str(v.ticket) && <Button color="inherit" disabled={busy} onClick={() => void followUp()}>Open a ticket</Button>}
      />
      {problem && <Alert severity="error">{problem}</Alert>}
      {str(v.ticket) && <Alert severity="info">Followed up as a ticket.</Alert>}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '2fr 1fr' }, alignItems: 'start' }}>
        <Stack spacing={2}>
          <Card title="Message">
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{str(v.message)}</Typography>
          </Card>
          <Card title="Screenshots">
            {shots.length === 0 ? <Empty>No screenshots.</Empty> : (
              <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
                {shots.map((f) => (
                  <a key={f.id} href={fileUrl(org.slug, f.id)} target="_blank" rel="noreferrer">
                    <Box component="img" src={fileUrl(org.slug, f.id)} alt={f.name ?? 'Screenshot'} sx={{ width: 140, height: 140, objectFit: 'cover', borderRadius: 1, border: 1, borderColor: 'divider' }} />
                  </a>
                ))}
              </Box>
            )}
          </Card>
        </Stack>
        <Stack spacing={2}>
          <Card title="Status">
            <SelectField label="Status" value={str(v.status)} options={PROBLEM_STATUSES} disabled={busy} onChange={(s) => void run(() => saveRecord(org.slug, 'problems', p, { status: s }))} />
          </Card>
          <Card title="Device">
            <KeyValues
              columns={1}
              items={[
                ['Email', str(v.email) || '—'],
                ['Phone', str(v.phone) || '—'],
                ['Platform', PLATFORMS.find((x) => x.value === v.platform)?.label ?? '—'],
                ['App version', str(v.appVersion) || '—'],
                ['System', str(v.deviceOs) || '—'],
                ['Device', str(v.deviceModel) || '—'],
                ['Screen', str(v.sourceScreen) || '—'],
                ['City', str(v.city) || '—'],
              ]}
            />
          </Card>
        </Stack>
      </Box>
    </Stack>
  );
}
