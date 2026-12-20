/** Who waits for which place or city, and the one email they get when it opens. */
import { Card, errorMessage, formatDate, formatDateTime, FormDialog, FormText, notifyError, notifySuccess, SectionHeader, Stat, StatusChip, useApi, useChoices, useConfirm, usePortal, useSchemaForm, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, Problem, useManager } from '../common.tsx';
import { Lines } from '../people.tsx';
import { countsPath, launch, peoplePath, takeOff, type Counts, type People, type Target, type Waiting } from './api.ts';
import { launchSchema } from './schemas.ts';

type Open = { what: 'people' | 'launch'; of: Target; people: People };
const TAP = { minHeight: 44 };
const everybody = (p: People) => p.waiting + p.told + p.skipped + p.failed;

export function Waitlist({ title }: Readonly<{ title: string }>) {
  const manager = useManager();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="People who want to know when you open near them. Each gets one email when you do." />
      {manager ? <Lists /> : <Alert severity="info">Only organization owners and admins see who waits.</Alert>}
    </Stack>
  );
}

function Lists() {
  const { org } = usePortal();
  const names = useChoices('locations', 'launchStatus');
  const { data, error, reload } = useApi<Counts>(countsPath(org.slug));
  const [open, setOpen] = useState<Open | null>(null);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const all = [...data.places, ...data.cities].map((l) => l.people);
  const sum = (of: (p: People) => number) => all.reduce((n, p) => n + of(p), 0);
  const cells = (of: Target, people: People) => [
    people.told, people.skipped + people.failed || '—',
    <Stack key="do" direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
      <Button size="small" color="inherit" aria-label={`See who waits: ${of.name}`} disabled={everybody(people) === 0} onClick={() => setOpen({ what: 'people', of, people })} sx={TAP}>See who</Button>
      <Button size="small" variant="outlined" color="inherit" aria-label={`Tell them: ${of.name}`} disabled={people.waiting === 0} onClick={() => setOpen({ what: 'launch', of, people })} sx={TAP}>Tell them</Button>
    </Stack>,
  ];
  return (
    <>
      <Typography variant="body2">People join at <Link href={data.page} target="_blank" rel="noopener" sx={{ overflowWrap: 'anywhere' }}>{data.page}</Link></Typography>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' } }}>
        <Stat label="Waiting" value={sum((p) => p.waiting)} />
        <Stat label="Told" value={sum((p) => p.told)} />
        <Stat label="Not reached" value={sum((p) => p.skipped + p.failed)} hint="They unsubscribed, or the email came back" />
      </Box>
      <Card title="Places">
        {data.places.length === 0 ? <Empty>No planned places. Add one under Locations and set its launch to Planned or Coming soon.</Empty> : (
          <Lines
            label="Places" heads={['Place', 'Launch', 'Waiting', 'Told', 'Not reached', 'Do']}
            rows={data.places.map((p) => ({
              id: p.id,
              cells: [
                p.name === p.city ? p.name : `${p.name}, ${p.city}`, [names.label(p.status), p.date && formatDate(p.date)].filter(Boolean).join(' · '),
                p.target ? `${p.people.waiting} of ${p.target}` : p.people.waiting, ...cells({ place: p.id, city: '', name: p.name }, p.people),
              ],
            }))}
          />
        )}
      </Card>
      <Card title="Cities without a place">
        {data.cities.length === 0 ? <Empty>Nobody asked for another city yet.</Empty> : (
          <Lines label="Cities" heads={['City', 'Waiting', 'Told', 'Not reached', 'Do']} rows={data.cities.map((c) => ({ id: c.key, cells: [c.city, c.people.waiting, ...cells({ place: '', city: c.key, name: c.city }, c.people)] }))} />
        )}
      </Card>
      {open?.what === 'people' && <PeopleDialog of={open.of} onClose={() => { setOpen(null); reload(); }} />}
      {open?.what === 'launch' && <LaunchDialog {...open} onClose={() => setOpen(null)} onSent={() => { setOpen(null); reload(); }} />}
    </>
  );
}

function LaunchDialog({ of, people, onClose, onSent }: Open & Readonly<{ onClose: () => void; onSent: () => void }>) {
  const { org } = usePortal();
  const { name, ...target } = of;
  const form = useSchemaForm(launchSchema, {
    defaultValues: { subject: `${org.name} is open in {{city}}`, text: 'Hello {{name}},\n\nwe are open in {{city}} now. Come and see us!' },
    onSubmit: async (v) => {
      const { sent, left } = await launch(org.slug, { ...v, ...target });
      notifySuccess(left > 0 ? `${sent} emails are on their way. ${left} people still wait: send again for the rest.` : `${sent} emails are on their way.`);
      onSent();
    },
  });
  return (
    <FormDialog title={`Tell those who wait for ${name}`} description={`${people.waiting} people get one email each. It cannot be taken back. Who unsubscribed gets none.`} form={form} submitLabel="Send the emails" busyLabel="Sending…" onClose={onClose}>
      <FormText name="subject" label="Subject" required />
      <FormText name="text" label="Text" hint="{{name}} is the person's name, {{city}} their city." required multiline minRows={5} />
    </FormDialog>
  );
}

const STATUS: Record<string, [string, Tone]> = { waiting: ['Waits', 'info'], queued: ['On its way', 'info'], sent: ['Told', 'good'], skipped: ['Unsubscribed', 'neutral'], failed: ['Not reached', 'bad'] };

function PeopleDialog({ of, onClose }: Readonly<{ of: Target; onClose: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [page, setPage] = useState(1);
  const { place, city } = of;
  const { data, error, reload } = useApi<Waiting>(peoplePath(org.slug, { place, city, page: String(page) }));
  const off = async (email: string) => {
    if (!(await confirm({ title: 'Take this address off the list?', message: `${email} is deleted from the list.`, confirmLabel: 'Take it off', destructive: true }))) return;
    await takeOff(org.slug, { place, city, email }).then(reload, (failure: unknown) => notifyError(errorMessage(failure)));
  };
  return (
    <Dialog open onClose={onClose} maxWidth="md" fullWidth aria-labelledby="waiting-title">
      <DialogTitle id="waiting-title" sx={{ overflowWrap: 'anywhere' }}>Who waits for {of.name}</DialogTitle>
      <DialogContent dividers>
        {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : (
          <Lines
            label="People" heads={['Email', 'Name', 'Since', 'State', 'Do']}
            rows={data.items.map((p) => ({
              id: p.email,
              cells: [
                p.email, p.name || '—', formatDateTime(p.at), <span key="s" title={p.error || undefined}><StatusChip label={STATUS[p.status]![0]} tone={STATUS[p.status]![1]} /></span>,
                <Button key="off" size="small" color="error" aria-label={`Take off ${p.email}`} onClick={() => void off(p.email)} sx={TAP}>Take off</Button>,
              ],
            }))}
          />
        )}
        {data && data.total > data.pageSize && <Pagination count={Math.ceil(data.total / data.pageSize)} page={page} onChange={(_, next) => setPage(next)} sx={{ mt: 2 }} />}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
