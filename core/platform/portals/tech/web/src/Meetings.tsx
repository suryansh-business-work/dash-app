/** Meetings a note taker joined for the team: send one to a Google Meet, read the notes, tick the action items and turn one into an issue. */
import { Card, DetailDrawer, formatDateTime, FormCheckbox, FormDateTime, FormDialog, FormSelect, FormText, SectionHeader, StatusChip, usePortal, useSchemaForm, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Loaded, Rows, useAct, More } from './common.tsx';
import {
  kindLabel, KINDS, LANGUAGES, makeIssue, meetingPath, meetingsPath, sendNoteTaker, sendSchema, STATUSES, tickAction, type ActionItem, type MeetingList, type MeetingNotes, type MeetingPage,
  type MeetingRequest,
} from './meetings.ts';

type Subject = { module: string; id: string };

const when = (at: string) => (at ? formatDateTime(at) : 'Now');

function StatusOf({ status }: Readonly<{ status: string }>) {
  const s = STATUSES[status];
  return <StatusChip label={s?.label ?? status} tone={s?.tone} />;
}

function SendDialog({ about, onClose, onDone }: Readonly<{ about?: Subject; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(sendSchema, {
    defaultValues: { title: '', meetUrl: '', scheduledAt: '', use: 'general', language: '', consent: false },
    onSubmit: async (v) => {
      const at = v.scheduledAt ? new Date(v.scheduledAt).toISOString() : undefined;
      await sendNoteTaker(org.slug, { title: v.title, meetUrl: v.meetUrl, use: v.use, consent: v.consent, scheduledAt: at, language: v.language || undefined, about });
      onDone();
    },
  });
  return (
    <FormDialog
      title="Send a note taker" description="It joins the Google Meet as a guest, listens and writes the notes. The team reads them here when it is done."
      submitLabel="Send" busyLabel="Sending…" form={form} onClose={onClose}
    >
      <FormText name="title" label="Meeting name" required autoFocus />
      <FormText name="meetUrl" label="Google Meet link" required placeholder="https://meet.google.com/abc-defg-hij" />
      <FormCheckbox name="consent" label="Everyone in the meeting was told that it is recorded and written down." />
      <More title={t('Time, kind and language')}>
        <FormDateTime name="scheduledAt" label="Starts" hint="Leave it empty and the note taker joins now." />
        <FormSelect name="use" label="Kind of meeting" options={KINDS} />
        <FormSelect name="language" label="Language" none="The organization's default" options={LANGUAGES} />
      </More>
    </FormDialog>
  );
}

function Requests({ items }: Readonly<{ items: MeetingRequest[] }>) {
  const state = (r: MeetingRequest) => ({
    sent: <StatusChip label="Waiting for an answer" tone="info" />,
    booked: <StatusChip label="The note taker will join" tone="good" />,
    refused: <StatusChip label="Not booked" tone="bad" />,
  }[r.state]);
  return (
    <Card title="Note takers sent">
      <Stack spacing={1}>
        {items.map((r) => (
          <Stack key={r.id} spacing={0.25}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography variant="body2" sx={{ fontWeight: 600 }}>{r.title}</Typography>
              {state(r)}
              <Typography variant="caption" color="text.secondary">{`${when(r.startsAt)} · ${kindLabel(r.use)} · ${r.by}`}</Typography>
              {r.url && <Link href={r.url} target="_blank" rel="noopener noreferrer">Open it in the Note Taker</Link>}
            </Stack>
            {r.state === 'refused' && <Typography variant="body2" color="error">{r.error}</Typography>}
          </Stack>
        ))}
      </Stack>
    </Card>
  );
}

/** A titled list of lines; nothing when there are none. */
function Lines({ label, items }: Readonly<{ label: string; items: string[] }>) {
  if (items.length === 0) return null;
  return (
    <div>
      <Typography variant="subtitle2">{label}</Typography>
      <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{items.map((t) => <li key={t}><Typography variant="body2">{t}</Typography></li>)}</Box>
    </div>
  );
}

function Actions({ items, busy, onTick, onIssue }: Readonly<{ items: ActionItem[]; busy: boolean; onTick: (i: ActionItem, done: boolean) => void; onIssue: (i: ActionItem) => void }>) {
  if (items.length === 0) return null;
  return (
    <div>
      <Typography variant="subtitle2">Action items</Typography>
      <Stack>
        {items.map((i) => (
          <Stack key={i.index} direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <FormControlLabel
              disabled={busy} checked={i.done} onChange={(_, done) => onTick(i, done)} control={<Checkbox size="small" />}
              label={<Typography variant="body2">{[i.text, i.owner && `· ${i.owner}`, i.due && `· ${i.due}`].filter(Boolean).join(' ')}</Typography>}
            />
            {i.issue ? <StatusChip label="Issue made" tone="good" /> : <Button size="small" color="inherit" disabled={busy} aria-label={`Make an issue of: ${i.text}`} onClick={() => onIssue(i)}>Make an issue</Button>}
          </Stack>
        ))}
      </Stack>
    </div>
  );
}

function Notes({ notes, status, ...rest }: Readonly<{ notes: MeetingNotes | null; status: string; busy: boolean; onTick: (i: ActionItem, done: boolean) => void; onIssue: (i: ActionItem) => void }>) {
  if (!notes) {
    const gone = status === 'failed' || status === 'cancelled';
    return <Alert severity="info">{gone ? 'There are no notes: the meeting was not recorded.' : 'The notes are not ready yet. They show here once they were read through in the Note Taker.'}</Alert>;
  }
  return (
    <Stack spacing={2}>
      <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{notes.summary}</Typography>
      <Lines label="Decisions" items={notes.decisions} />
      <Actions items={notes.actionItems} {...rest} />
      <Lines label="Follow-ups" items={notes.followUps} />
      <Lines label="Blockers" items={notes.blockers} />
    </Stack>
  );
}

function MeetingDrawer({ id, title, onClose, onChanged }: Readonly<{ id: string; title: string; onClose: () => void; onChanged: () => void }>) {
  const { org } = usePortal();
  const { act, busy } = useAct();
  return (
    <DetailDrawer open onClose={onClose} title={title} width="md">
      <Loaded<MeetingPage> path={meetingPath(org.slug, id)}>
        {({ meeting, notes }, reload) => {
          const changed = () => { reload(); onChanged(); };
          return (
            <Stack spacing={2}>
              <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                <StatusOf status={meeting.status} />
                <Typography variant="caption" color="text.secondary">{`${kindLabel(meeting.use)} · ${when(meeting.startsAt)}`}</Typography>
              </Stack>
              <Notes
                notes={notes} status={meeting.status} busy={busy}
                onTick={(i, done) => void act(() => tickAction(org.slug, id, i.index, done).then(changed), 'Saved.')}
                onIssue={(i) => void act(() => makeIssue(org.slug, id, i.index).then(changed), 'The issue was made.')}
              />
              <Box><Button color="inherit" variant="outlined" href={meeting.url} target="_blank" rel="noopener noreferrer">Open the whole meeting in the Note Taker</Button></Box>
            </Stack>
          );
        }}
      </Loaded>
    </DetailDrawer>
  );
}

/** The meetings, all of them or those about one record, and the button that sends a note taker. */
function MeetingsOf({ about, noun, empty }: Readonly<{ about?: Subject; noun: string; empty: string }>) {
  const { org } = usePortal();
  const [sending, setSending] = useState(false);
  const [opened, setOpened] = useState<{ id: string; title: string } | null>(null);
  return (
    <Loaded<MeetingList> path={meetingsPath(org.slug, about)}>
      {({ items, requests, openItems }, reload) => (
        <Stack spacing={2}>
          <Box><Button variant="contained" color="inherit" onClick={() => setSending(true)}>Send a note taker</Button></Box>
          {openItems > 0 && <Alert severity="info">{`${openItems} action ${openItems === 1 ? 'item is' : 'items are'} not done yet.`}</Alert>}
          {requests.length > 0 && <Requests items={requests} />}
          <Rows
            label={noun} empty={empty}
            head={['Meeting', 'About', 'Kind', 'Starts', 'Status', 'Open items', 'Notes']}
            rows={items.map((m) => ({
              key: m.id,
              cells: [
                m.title, m.about.module === 'meetings' ? '—' : m.about.label, kindLabel(m.use), when(m.startsAt), <StatusOf key="s" status={m.status} />, m.hasNotes ? m.openItems : '—',
                <Button key="n" color="inherit" aria-label={`Notes of ${m.title}`} onClick={() => setOpened({ id: m.id, title: m.title })}>Notes</Button>,
              ],
            }))}
          />
          {sending && <SendDialog about={about} onClose={() => setSending(false)} onDone={() => { setSending(false); reload(); }} />}
          {opened && <MeetingDrawer key={opened.id} id={opened.id} title={opened.title} onClose={() => setOpened(null)} onChanged={reload} />}
        </Stack>
      )}
    </Loaded>
  );
}

/** The screen of meetings that are about no record, with those that are about one as well. */
export function Meetings({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Send a note taker to a Google Meet and read the notes here. Everyone in the team sees every meeting, and anyone can tick an action item or make an issue of it." />
      <MeetingsOf noun="Meetings" empty="No meeting yet. Send a note taker to one." />
    </Stack>
  );
}

/** The notes of the meetings about one incident, release or issue: the post-mortem of an incident, for one. */
export function AboutMeetings({ module, id, title }: Readonly<{ module: string; id: string; title: string }>) {
  return (
    <Card title={title}>
      <MeetingsOf about={{ module, id }} noun={title} empty="No meeting about this yet. Send a note taker to the call and the notes show here." />
    </Card>
  );
}
