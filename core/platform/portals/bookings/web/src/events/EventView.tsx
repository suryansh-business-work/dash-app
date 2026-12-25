/** One event: who comes, who waits, and opening, changing, copying, closing or calling it off. */
import {
  Card, DetailHero, DetailPage, fileUrl, FormDateTime, FormDialog, FormSelect, FormText, KeyValues, notifySuccess, request, rules, StatTile, StatusChip, useApi, useChoices, useConfirm, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { EventBooking, EventPage, Waiting } from '../api.ts';
import { DeclineRequest } from '../bookings/BookingDialogs.tsx';
import { act, Choice, free, Line, Lines, longDay, money, people, ratings, send, span, stars, useDesk, when } from '../common.tsx';
import { GroupTab } from './GroupTab.tsx';

type Values = {
  title: string; status: string; startsAt: string; endsAt: string; timeZone: string; seats: number; booked: number; waiting: number; interested: number; attended: number; minGuests?: number; closesAt: string;
  price: number; category?: string; cancelReason?: string; cancelNote?: string; series?: string; closed?: boolean; image?: { id: string };
};

function CopyEvent({ id, onClose }: Readonly<{ id: string; onClose: () => void }>) {
  const { api, go } = useDesk('events');
  const form = useSchemaForm(y.object({ start: y.string().required('Choose when it starts.') }), {
    defaultValues: { start: '' }, onSubmit: async (body) => { go(`/${(await send<EventPage>('POST', api(`events/${id}/copy`), body)).record.id}`); onClose(); },
  });
  return (
    <FormDialog title="Copy this event" description="Everything but the people, as a draft." submitLabel="Copy" busyLabel="Copying…" maxWidth="xs" form={form} onClose={onClose}>
      <FormDateTime name="start" label="The new one starts" required />
    </FormDialog>
  );
}

function CallOff({ e, onClose, onDone }: Readonly<{ e: EventPage; onClose: () => void; onDone: (e: EventPage) => void }>) {
  const { api } = useDesk('events');
  const reasons = useChoices('events', 'cancelReason').offered();
  const form = useSchemaForm(y.object({ reason: y.string().required('Choose a reason.'), note: rules.text(1000) }), {
    defaultValues: { reason: '', note: '' }, onSubmit: async (body) => { onDone(await send('POST', api(`events/${e.record.id}/cancel`), body)); onClose(); },
  });
  return (
    <FormDialog title="Call this event off?" description="Every booking is cancelled with all the money back, and everybody gets a message." submitLabel="Call it off" busyLabel="Calling off…" danger form={form} onClose={onClose}>
      <FormSelect name="reason" label="Reason" required options={reasons} />
      <FormText name="note" label="What people are told" multiline minRows={2} />
    </FormDialog>
  );
}

function WriteAll({ e, onClose, onDone }: Readonly<{ e: EventPage; onClose: () => void; onDone: (e: EventPage) => void }>) {
  const { api } = useDesk('events');
  const form = useSchemaForm(y.object({ text: rules.text(2000).required('Write a message.') }), {
    defaultValues: { text: '' }, onSubmit: async (body) => { onDone(await send('POST', api(`events/${e.record.id}/say`), body)); notifySuccess('The message is on its way.'); onClose(); },
  });
  return (
    <FormDialog title="Write to everybody who booked" description="Each of them gets it by email with a link to their booking, where they can answer." submitLabel="Send" busyLabel="Sending…" form={form} onClose={onClose}>
      <FormText name="text" label="Message" multiline minRows={4} required />
    </FormDialog>
  );
}

function SaidToAll({ e, zone }: Readonly<{ e: EventPage; zone: string }>) {
  return (
    <Lines title="Messages to everybody" empty="Nothing was sent yet.">
      {e.said.toReversed().map((s) => <Line key={s.at + s.text} main={<span style={{ whiteSpace: 'pre-line' }}>{s.text}</span>} detail={`${when(s.at, zone)} · ${s.by} · ${s.to === 1 ? '1 booking' : `${s.to} bookings`}`} />)}
    </Lines>
  );
}

function Comers({ list, onAccept, onDecline }: Readonly<{ list: EventBooking[]; onAccept: (b: EventBooking) => void; onDecline: (b: EventBooking) => void }>) {
  const { open } = useDesk('events');
  return (
    <Lines title="Who booked" empty="Nobody has booked yet.">
      {list.map((b) => (
        <Line
          key={b.id} main={<Link component="button" onClick={() => open('bookings', `/${b.id}`)}>{b.name}</Link>}
          detail={[b.number, people(b.guests), b.ticketType, free(b.price), b.email, b.phone, b.attended > 0 && `${b.attended} came`].filter(Boolean).join(' · ')}
          end={(
            <>
              <Choice value={b.status} /><Choice field="payment" value={b.payment} />
              {b.waitTeam && b.status === 'pending' && (
                <>
                  <Button color="inherit" variant="outlined" aria-label={`Accept ${b.name}`} onClick={() => onAccept(b)}>Accept</Button>
                  <Button color="inherit" aria-label={`Decline ${b.name}`} onClick={() => onDecline(b)}>Decline</Button>
                </>
              )}
            </>
          )}
        />
      ))}
    </Lines>
  );
}

function Waitlist({ list, zone, onLeave }: Readonly<{ list: Waiting[]; zone: string; onLeave: (w: Waiting) => void }>) {
  return (
    <Lines title="Waiting list" empty="Nobody is waiting.">
      {list.map((w) => (
        <Line
          key={w.id} main={w.name} detail={[people(w.guests), w.ticketType, w.email, w.status === 'offered' && `offered until ${when(w.offeredUntil, zone)}`].filter(Boolean).join(' · ')}
          end={<><Choice module="waitlist" value={w.status} />{(w.status === 'waiting' || w.status === 'offered') && <Button color="inherit" onClick={() => onLeave(w)}>Take off</Button>}</>}
        />
      ))}
    </Lines>
  );
}

function Tickets({ e }: Readonly<{ e: EventPage }>) {
  return (
    <Lines title="Kinds of tickets" empty="">
      {e.plan.types.map((t) => <Line key={t.id} main={t.name} detail={[free(t.price), t.note].filter(Boolean).join(' · ')} end={<>{`${e.sold[t.id] ?? 0} of ${t.seats}`}<StatusChip label={t.on ? 'On sale' : 'Off'} tone={t.on ? 'good' : 'neutral'} /></>} />)}
    </Lines>
  );
}

function About({ e }: Readonly<{ e: EventPage }>) {
  const { org, open } = useDesk('events');
  const v = e.record.values as unknown as Values;
  const category = useChoices('events', 'category');
  const reason = useChoices('events', 'cancelReason');
  return (
    <Card title="About">
      <Stack spacing={2}>
        {v.image && <img src={fileUrl(org, v.image.id)} alt="" style={{ maxWidth: 320, width: '100%', borderRadius: 4 }} />}
        <KeyValues items={[
          ['Category', v.category && category.label(v.category)], ['Place', e.place], ['Led by', e.leader], ['Room', e.room], ['Booking closes', when(v.closesAt, v.timeZone)],
          ['People it needs', e.plan.minGuests > 0 && e.plan.minGuests], ['Costs', e.plan.cost > 0 && money(e.plan.cost)], ['Not paid for by bookings yet', e.plan.cost > e.worth && money(e.plan.cost - e.worth)], ['Interested', v.interested], ['On the booking page', e.plan.public ? <Link key="page" href={e.page} target="_blank" rel="noopener noreferrer">{e.page}</Link> : 'No'],
          ['Who finds it', e.plan.public && e.plan.unlisted && 'Only people with the link'],
          ['Approval', e.plan.approval && 'You approve each booking'],
          ['Repeats', v.series && <Link key="series" component="button" onClick={() => open('series', `/${v.series}`)}>See all dates</Link>],
          ['Why it was cancelled', v.status === 'cancelled' && [v.cancelReason && reason.label(v.cancelReason), v.cancelNote].filter(Boolean).join('. ')],
        ]} />
        {e.plan.description && <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{e.plan.description}</Typography>}
      </Stack>
    </Card>
  );
}

export function EventView({ id }: Readonly<{ id: string }>) {
  const { api, home, boss, go, open: show } = useDesk('events');
  const confirm = useConfirm();
  const state = useApi<EventPage>(api(`events/${id}`));
  const [after, setAfter] = useState<EventPage | null>(null);
  const [asking, setAsking] = useState<'copy' | 'off' | 'write' | null>(null);
  const [declining, setDeclining] = useState('');
  const e = after ?? state.data;
  if (!e) return <DetailPage backTo={home} backLabel="Events" hero={null} loading={!state.error} error={state.error} onRetry={state.reload} />;
  const v = e.record.values as unknown as Values;
  const step = (name: string, done: string) => void act(async () => setAfter(await send<EventPage>('POST', api(`events/${id}/${name}`))), done);
  const again = async () => setAfter(await request<EventPage>(api(`events/${id}`)));
  const leave = (w: Waiting) => void act(async () => { await send('POST', api(`waitlist/${w.id}/leave`)); await again(); }, `${w.name} is off the list.`);
  const accept = (b: EventBooking) => void act(async () => { await send('POST', api(`bookings/${b.id}/confirm`)); await again(); }, `${b.name} is accepted.`);
  const complete = async () => {
    if (await confirm({ title: 'Close this event?', message: 'People who were not checked in count as not come. You can still change each one.', confirmLabel: 'Close' })) step('complete', 'The event is closed.');
  };
  const begun = Date.parse(v.startsAt) <= Date.now();
  const live = v.status === 'draft' || v.status === 'published';
  const open = v.status === 'published' && !begun;
  const shut = open && Boolean(v.closed);
  const short = open && v.booked < e.plan.minGuests;
  const comes = e.bookings.some((b) => ['pending', 'confirmed', 'completed'].includes(b.status));
  const waiting = e.waitlist.filter((w) => w.status === 'waiting' || w.status === 'offered').length;
  return (
    <>
      <DetailPage
        backTo={home} backLabel="Events" tabsLabel="Parts of the event"
        hero={(
          <DetailHero
            title={v.title} subtitle={`${longDay(v.startsAt, v.timeZone)}, ${span(v.startsAt, v.endsAt, v.timeZone)} (${v.timeZone})`} chips={<><Choice module="events" value={v.status} />{shut && <StatusChip label="Booking is closed" tone="warn" />}</>}
            actions={(
              <>
                {!begun && (v.status === 'draft' || v.status === 'cancelled') && <Button variant="contained" color="inherit" onClick={() => step('publish', 'It is open for booking.')}>{v.status === 'draft' ? 'Open for booking' : 'Open it again'}</Button>}
                {v.status === 'published' && <Button color="inherit" variant="outlined" onClick={() => show('check-in', `?event=${id}`)}>Check in</Button>}
                {open && <Button color="inherit" variant="outlined" onClick={() => (shut ? step('open-booking', 'It takes bookings again.') : step('close-booking', 'It takes no new bookings now.'))}>{shut ? 'Take bookings again' : 'Stop booking'}</Button>}
                {live && !begun && <Button color="inherit" variant="outlined" onClick={() => go(`/${id}/edit`)}>Change</Button>}
                {v.status === 'published' && begun && <Button color="inherit" variant="outlined" onClick={() => void complete()}>Close</Button>}
                {comes && <Button color="inherit" variant="outlined" onClick={() => setAsking('write')}>Write to everybody</Button>}
                <Button color="inherit" variant="outlined" onClick={() => setAsking('copy')}>Copy</Button>
                {boss && live && <Button color="error" variant="outlined" onClick={() => setAsking('off')}>Call off</Button>}
              </>
            )}
            stats={(
              <>
                <StatTile label="Booked" value={`${v.booked} of ${v.seats}`} hint={short ? `${e.plan.minGuests - v.booked} more needed` : undefined} />
                <StatTile label="Came" value={v.attended} />
                <StatTile label="Waiting" value={waiting} />
                <StatTile label="Price" value={free(e.plan.price)} hint={e.plan.types.length > 1 ? 'The lowest one' : undefined} />
                <StatTile label="Worth" value={money(e.worth)} />
                {e.rating.count > 0 && <StatTile label="Rating" value={stars(e.rating)} hint={ratings(e.rating.count)} />}
              </>
            )}
          />
        )}
        tabs={[
          { value: 'people', label: 'Who booked', count: e.bookings.length, content: <Comers list={e.bookings} onAccept={accept} onDecline={(b) => setDeclining(b.id)} /> },
          ...(e.plan.types.length > 0 ? [{ value: 'tickets', label: 'Tickets', count: e.plan.types.length, content: <Tickets e={e} /> }] : []),
          { value: 'waiting', label: 'Waiting list', count: waiting, content: <Waitlist list={e.waitlist} zone={v.timeZone} onLeave={leave} /> },
          { value: 'said', label: 'Messages', count: e.said.length, content: <SaidToAll e={e} zone={v.timeZone} /> }, { value: 'about', label: 'About', content: <About e={e} /> },
          ...(e.plan.chat ? [{ value: 'group', label: 'Group chat', content: <GroupTab id={id} zone={v.timeZone} /> }] : []),
        ]}
      />
      {declining && <DeclineRequest id={declining} onClose={() => setDeclining('')} onDone={() => void again()} />}
      {asking === 'copy' && <CopyEvent id={id} onClose={() => setAsking(null)} />}
      {asking === 'write' && <WriteAll e={e} onClose={() => setAsking(null)} onDone={setAfter} />}
      {asking === 'off' && <CallOff e={e} onClose={() => setAsking(null)} onDone={setAfter} />}
    </>
  );
}
