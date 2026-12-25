/** The note taker of the AI portal at the online meetings of bookings: sending it from a booking, and the notes there and on one page. */
import {
  Card, DetailDrawer, formatDateTime, FormCheckbox, FormDialog, FormSelect, MEETING_KINDS, MEETING_LANGUAGES, MEETING_STATUSES, meetingKindLabel, StatusChip, useApi, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { About, Booking, Meeting, MeetingItem, MeetingPage, Meetings } from '../api.ts';
import { act, Line, Lines, Loaded, Page, send, useDesk } from '../common.tsx';

const ASKS = { sent: { label: 'Waiting for an answer', tone: 'info' }, booked: { label: 'It will join', tone: 'good' }, refused: { label: 'Not sent', tone: 'bad' } } as const;

const TOLD = 'Tick this when everyone was told.';
const sendSchema = y.object({ use: y.string().required(), language: y.string().default(''), consent: y.boolean().oneOf([true], TOLD).required(TOLD) });

function SendDialog({ booking, onClose, onDone }: Readonly<{ booking: string; onClose: () => void; onDone: () => void }>) {
  const { api } = useDesk();
  const form = useSchemaForm(sendSchema, {
    defaultValues: { use: 'general', language: '', consent: false },
    onSubmit: async (how) => { await send('POST', api(`bookings/${booking}/meetings`), how); onDone(); onClose(); },
  });
  return (
    <FormDialog
      title="Send the note taker" description="It joins the Google Meet of this booking as a guest when it starts, listens and writes the notes. Your team reads them here."
      submitLabel="Send" busyLabel="Sending…" maxWidth="xs" form={form} onClose={onClose}
    >
      <FormSelect name="use" label="Kind of meeting" options={MEETING_KINDS} />
      <FormSelect name="language" label="Language" none="The organization's default" options={MEETING_LANGUAGES} />
      <FormCheckbox name="consent" label="Everyone in the meeting was told that it is recorded and written down." />
    </FormDialog>
  );
}

function Part({ title, lines }: Readonly<{ title: string; lines: string[] }>) {
  if (lines.length === 0) return null;
  return <Lines title={title} empty="">{lines.map((text) => <Line key={text} main={text} />)}</Lines>;
}

function Items({ items, onTick }: Readonly<{ items: MeetingItem[]; onTick: (index: number, item: MeetingItem) => void }>) {
  if (items.length === 0) return null;
  return (
    <Card title="Action items">
      <Stack>
        {items.map((item, i) => (
          <FormControlLabel
            key={item.text} label={[item.text, item.owner, item.due].filter(Boolean).join(' · ')}
            control={<Checkbox size="small" checked={item.done} onChange={() => onTick(i, item)} />}
          />
        ))}
      </Stack>
    </Card>
  );
}

function Notes({ meeting, onClose, onChanged }: Readonly<{ meeting: Meeting; onClose: () => void; onChanged: () => void }>) {
  const { api } = useDesk();
  const path = api(`meetings/${meeting.id}`);
  const state = useApi<MeetingPage>(path);
  const tick = (index: number, { text, done }: MeetingItem) => void act(async () => {
    await send('POST', `${path}/actions/${index}`, { text, done: !done });
    state.reload();
    onChanged();
  }, 'Saved.');
  return (
    <DetailDrawer open onClose={onClose} title={meeting.title} width="md">
      <Loaded state={state}>
        {({ notes }) => (
          <Stack spacing={2}>
            {notes ? (
              <>
                <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{notes.summary}</Typography>
                <Part title="Decisions" lines={notes.decisions} />
                <Items items={notes.actionItems} onTick={tick} />
                <Part title="Follow-ups" lines={notes.followUps} />
                <Part title="Blockers" lines={notes.blockers} />
              </>
            ) : <Alert severity="info">There are no notes yet. They show here once somebody read them through in the Note Taker.</Alert>}
            <div><Button color="inherit" variant="outlined" href={meeting.url} target="_blank" rel="noopener noreferrer">Open the whole meeting</Button></div>
          </Stack>
        )}
      </Loaded>
    </DetailDrawer>
  );
}

function List({ all, linked, onChanged }: Readonly<{ all: Meetings; linked: boolean; onChanged: () => void }>) {
  const { open } = useDesk();
  const [reading, setReading] = useState<Meeting | null>(null);
  const of = (about: About) => linked && <Link component="button" onClick={() => open(about.module, `/${about.id}`)}>{about.label}</Link>;
  const facts = (m: { startsAt: string; use: string }) => [m.startsAt && formatDateTime(m.startsAt), meetingKindLabel(m.use)].filter(Boolean).join(' · ');
  return (
    <>
      <Lines title="Meetings" empty="The note taker was at no meeting yet.">
        {all.items.map((m) => (
          <Line
            key={m.id} main={of(m.about) || m.title} detail={[facts(m), m.openItems > 0 && `${m.openItems} to do`].filter(Boolean).join(' · ')}
            end={(
              <>
                <StatusChip label={MEETING_STATUSES[m.status]?.label ?? m.status} tone={MEETING_STATUSES[m.status]?.tone} />
                <Button color="inherit" aria-label={`Notes of ${m.title}`} onClick={() => setReading(m)}>Notes</Button>
              </>
            )}
          />
        ))}
      </Lines>
      {all.requests.length > 0 && (
        <Lines title="Sent" empty="">
          {all.requests.map((a) => <Line key={a.id} main={of(a.about) || a.title} detail={[facts(a), a.by, a.error].filter(Boolean).join(' · ')} end={<StatusChip {...ASKS[a.state]} />} />)}
        </Lines>
      )}
      {reading && <Notes meeting={reading} onClose={() => setReading(null)} onChanged={onChanged} />}
    </>
  );
}

/** The meetings of one booking, and sending the note taker there. */
export function BookingMeetings({ b }: Readonly<{ b: Booking }>) {
  const { api } = useDesk();
  const state = useApi<Meetings>(api(`bookings/${b.record.id}/meetings`));
  const [sending, setSending] = useState(false);
  const { status, endsAt } = b.record.values as { status: string; endsAt: string };
  const ahead = status === 'confirmed' && Date.parse(endsAt) > Date.now();
  const joinable = b.link.startsWith('https://meet.google.com/');
  return (
    <Stack spacing={2}>
      {ahead && joinable && <div><Button variant="contained" color="inherit" onClick={() => setSending(true)}>Send the note taker</Button></div>}
      {ahead && !joinable && <Alert severity="info">The note taker joins Google Meet. Give this booking a Meet link under Change, and you can send it.</Alert>}
      <Loaded state={state}>{(all) => <List all={all} linked={false} onChanged={state.reload} />}</Loaded>
      {sending && <SendDialog booking={b.record.id} onClose={() => setSending(false)} onDone={state.reload} />}
    </Stack>
  );
}

/** All of them on one page. */
export function MeetingsSection({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk('notetaker');
  const state = useApi<Meetings>(api('meetings'));
  return (
    <Page title={title} description="The online meetings of bookings that the note taker joined, with its notes. Send it from the page of a booking.">
      <Loaded state={state}>{(all) => <List all={all} linked onChanged={state.reload} />}</Loaded>
    </Page>
  );
}
