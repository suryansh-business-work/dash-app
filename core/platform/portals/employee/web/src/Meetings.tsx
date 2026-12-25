/** Meetings a note taker joined: send one to a Google Meet, read the notes, tick the action items given to me, and the standups. */
import {
  Card, DataTable, DetailDrawer, FormCheckbox, FormDateTime, FormDialog, FormSelect, FormText, formatDateTime, KeyValues, SectionHeader, StatusChip, UrlTabs, useApi, useParam,
  usePortal, useSchemaForm, type DataColumn, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Loaded, Said, tried, More } from './common.tsx';
import {
  KINDS, kindLabel, LANGUAGES, meetingPath, meetingsPath, sendNoteTaker, sendSchema, STATUSES, tickItem, type ActionItem, type MeetingList, type MeetingPage, type MeetingRequest,
  type MeetingRow, type Person, type Standup,
} from './meetings.ts';

const when = (at: string) => (at ? formatDateTime(at) : 'Now');

function StatusOf({ status }: Readonly<{ status: string }>) {
  const s = STATUSES[status];
  return <StatusChip label={s?.label ?? status} tone={s?.tone} />;
}

function SendDialog({ people, onClose, onDone }: Readonly<{ people: Person[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(sendSchema, {
    defaultValues: { title: '', meetUrl: '', scheduledAt: '', use: 'general', language: '', about: '', consent: false },
    onSubmit: async (v) => {
      await sendNoteTaker(org.slug, {
        title: v.title, meetUrl: v.meetUrl, use: v.use, consent: v.consent,
        scheduledAt: v.scheduledAt ? new Date(v.scheduledAt).toISOString() : undefined, language: v.language || undefined, about: v.about || undefined,
      });
      onDone();
    },
  });
  return (
    <FormDialog
      title="Send a note taker" description="It joins the Google Meet as a guest, listens and writes the notes. You read them here when it is done."
      submitLabel="Send" busyLabel="Sending…" form={form} onClose={onClose}
    >
      <FormText name="title" label="Meeting name" required autoFocus />
      <FormText name="meetUrl" label="Google Meet link" required placeholder="https://meet.google.com/abc-defg-hij" />
      <FormCheckbox name="consent" label="Everyone in the meeting was told that it is recorded and written down." />
      <More title={t('Time, kind and people')}>
        {people.length > 0 && <FormSelect name="about" label="Who it is about" none="Me" options={people.map((p) => ({ value: p.email, label: p.name || p.email }))} hint="Your managers and the person see it as theirs too." />}
        <FormDateTime name="scheduledAt" label="Starts" hint="Leave it empty and the note taker joins now." />
        <FormSelect name="use" label="Kind of meeting" options={KINDS} />
        <FormSelect name="language" label="Language" none="The organization's default" options={LANGUAGES} />
      </More>
    </FormDialog>
  );
}

function Requests({ items }: Readonly<{ items: MeetingRequest[] }>) {
  const open = (r: MeetingRequest) => r.url && <Link href={r.url} target="_blank" rel="noopener noreferrer">Open it in the Note Taker</Link>;
  const line = (r: MeetingRequest) => ({
    sent: <StatusChip label="Waiting for an answer" tone="info" />,
    booked: <StatusChip label="The note taker will join" tone="good" />,
    refused: <StatusChip label="Not booked" tone="bad" />,
  }[r.status]);
  return (
    <Card title="Note takers you sent">
      <Stack spacing={1}>
        {items.map((r) => (
          <Stack key={r.id} spacing={0.25}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography variant="body2" sx={{ fontWeight: 600 }}>{r.title}</Typography>
              {line(r)}
              <Typography variant="caption" color="text.secondary">{`${when(r.scheduledAt)} · ${kindLabel(r.use)}`}</Typography>
              {open(r)}
            </Stack>
            {r.status === 'refused' && <Typography variant="body2" color="error">{r.error}</Typography>}
          </Stack>
        ))}
      </Stack>
    </Card>
  );
}

/** A titled list; without lines nothing, or `empty` when it is given. */
function Bullets({ label, items, empty }: Readonly<{ label: string; items: string[]; empty?: string }>) {
  if (items.length === 0 && !empty) return null;
  return (
    <div>
      <Typography variant="subtitle2">{label}</Typography>
      {items.length === 0 && <Typography variant="body2" color="text.secondary">{empty}</Typography>}
      <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{items.map((t) => <li key={t}><Typography variant="body2">{t}</Typography></li>)}</Box>
    </div>
  );
}

function StandupLines({ standup }: Readonly<{ standup: Standup }>) {
  return (
    <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))' }}>
      <Bullets label="Yesterday" items={standup.yesterday} empty="Nothing said" />
      <Bullets label="Today" items={standup.today} empty="Nothing said" />
      <Bullets label="Blockers" items={standup.blockers} empty="Nothing said" />
    </Box>
  );
}

function Items({ items, onTick }: Readonly<{ items: ActionItem[]; onTick: (item: ActionItem, done: boolean) => void }>) {
  if (items.length === 0) return null;
  return (
    <div>
      <Typography variant="subtitle2">Action items</Typography>
      <Stack>
        {items.map((i) => (
          <FormControlLabel
            key={i.index} disabled={!i.canTick} checked={i.done} onChange={(_, done) => onTick(i, done)} control={<Checkbox size="small" />}
            label={<Typography variant="body2">{[i.text, i.owner && `· ${i.owner}`, i.due && `· ${i.due}`].filter(Boolean).join(' ')}{i.mine && <StatusChip label="Yours" tone="info" />}</Typography>}
          />
        ))}
      </Stack>
    </div>
  );
}

function Notes({ page, onTick }: Readonly<{ page: MeetingPage; onTick: (item: ActionItem, done: boolean) => void }>) {
  const { notes, standup, meeting } = page;
  if (!notes) return <Alert severity="info">{meeting.status === 'failed' || meeting.status === 'cancelled' ? 'There are no notes: the meeting was not recorded.' : 'The notes are not ready yet. They show here once they were read through in the Note Taker.'}</Alert>;
  return (
    <Stack spacing={2}>
      {standup && <Card title="Standup"><StandupLines standup={standup} /></Card>}
      <Said label="Summary">{notes.summary}</Said>
      <Bullets label="Decisions" items={notes.decisions} />
      <Items items={notes.items} onTick={onTick} />
      <Bullets label="Follow-ups" items={notes.followUps} />
      {!standup && <Bullets label="Blockers" items={notes.blockers} />}
    </Stack>
  );
}

function MeetingDrawer({ id, onClose, onChanged }: Readonly<{ id: string; onClose: () => void; onChanged: () => void }>) {
  const { org } = usePortal();
  const state = useApi<MeetingPage>(meetingPath(org.slug, id));
  const tick = async (item: ActionItem, done: boolean) => {
    if (await tried(() => tickItem(org.slug, id, item.index, done))) {
      state.reload();
      onChanged();
    }
  };
  const m = state.data?.meeting;
  return (
    <DetailDrawer
      open onClose={onClose} title={m?.title ?? 'Meeting'} subtitle={m ? `${kindLabel(m.use)} · ${when(m.scheduledAt)}` : undefined}
      footer={m && <Button color="inherit" variant="outlined" href={m.url} target="_blank" rel="noopener noreferrer">Open the whole meeting in the Note Taker</Button>}
    >
      <Loaded state={state}>
        {(page) => (
          <Stack spacing={2}>
            <KeyValues columns={3} items={[
              ['Status', <StatusOf key="s" status={page.meeting.status} />], ['About', page.meeting.aboutMe ? 'You' : page.meeting.about || '—'],
              ['Sent by', page.meeting.mine ? 'You' : 'Someone else'],
            ]} />
            <Notes page={page} onTick={tick} />
          </Stack>
        )}
      </Loaded>
    </DetailDrawer>
  );
}

const COLUMNS: DataColumn<MeetingRow>[] = [
  { field: 'title', header: 'Meeting', hideable: false },
  { field: 'use', header: 'Kind', type: 'enum', options: KINDS, render: (m) => kindLabel(m.use) },
  { field: 'scheduledAt', header: 'Starts', type: 'datetime', render: (m) => when(m.scheduledAt) },
  { field: 'about', header: 'About', render: (m) => (m.aboutMe ? 'You' : m.about || '—') },
  { field: 'status', header: 'Status', render: (m) => <StatusOf status={m.status} /> },
  { field: 'openItems', header: 'Yours to do', type: 'number', align: 'right', render: (m) => (m.hasNotes ? m.openItems : '—') },
];

function Standups({ rows, onOpen }: Readonly<{ rows: MeetingRow[]; onOpen: (id: string) => void }>) {
  const withNotes = rows.filter((m) => m.standup);
  if (withNotes.length === 0) return <Alert severity="info">No standup notes yet. Send a note taker to a standup and choose the kind Standup.</Alert>;
  return (
    <Stack spacing={2}>
      {withNotes.map((m) => (
        <Card key={m.id} title={`${m.title} · ${when(m.scheduledAt)}`} action={<Button color="inherit" onClick={() => onOpen(m.id)}>Open notes</Button>}>
          <StandupLines standup={m.standup!} />
        </Card>
      ))}
    </Stack>
  );
}

export function Meetings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const state = useApi<MeetingList>(meetingsPath(org.slug));
  const [open, setOpen] = useParam('meeting');
  const [sending, setSending] = useState(false);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Send a note taker to a Google Meet and read the notes here. You see your own meetings, the ones about you, and those about the people who report to you."
        actions={<Button variant="contained" color="inherit" onClick={() => setSending(true)}>Send a note taker</Button>}
      />
      <Loaded state={state}>
        {({ items, requests, openItems, people }) => (
          <Stack spacing={2}>
            {openItems > 0 && <Alert severity="info">{`${openItems} action ${openItems === 1 ? 'item is' : 'items are'} given to you.`}</Alert>}
            {requests.length > 0 && <Requests items={requests} />}
            <UrlTabs label="Meetings" items={[
              {
                value: 'meetings', label: 'Meetings',
                content: <DataTable tableId="meetings" ariaLabel="Meetings" columns={COLUMNS} rows={items} getRowId={(m) => m.id} rowLabel={(m) => m.title} onRowClick={(m) => setOpen(m.id)} savedViews={false} emptyText="No meeting yet. Send a note taker to one." />,
              },
              { value: 'standups', label: 'Standups', content: <Standups rows={items} onOpen={setOpen} /> },
            ]} />
            {sending && <SendDialog people={people} onClose={() => setSending(false)} onDone={() => { setSending(false); state.reload(); }} />}
          </Stack>
        )}
      </Loaded>
      {open && <MeetingDrawer key={open} id={open} onClose={() => setOpen(null)} onChanged={state.reload} />}
    </Stack>
  );
}
