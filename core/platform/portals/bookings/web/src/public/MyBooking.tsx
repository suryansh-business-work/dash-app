/** `/my#<key>`: one booking, for whoever holds its private link: tickets, paying, moving, cancelling and asking. */
import {
  downloadBlob, errorMessage, Form, FormDialog, FormSelect, FormSubmit, FormText, KeyValues, Loading, notifyError, notifySuccess, rules, useApi, useSchemaForm, withQuery, y, type FormOption,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { useLocation } from 'react-router-dom';
import { longDay, people, Side, span, when } from '../common.tsx';
import { FormSlots } from '../SlotPicker.tsx';
import { browser, fileWithKey, useVisit, withKey, type EventList, type Mine } from './page.ts';
import { Block, Note, PlaceText, Rules, Title, Words } from './parts.tsx';

/** What every part of the page gets: the booking, and a way to change it (`/my/<step>`). */
type Part = Readonly<{ b: Mine; change: (step: string, body: object) => Promise<Mine> }>;
type DialogPart = Part & Readonly<{ onClose: () => void }>;

/** A ticket's code as a picture: white around it in the dark as well, or scanners do not see it. */
function Qr({ rows, label }: Readonly<{ rows: string[]; label: string }>) {
  const size = rows.length + 8;
  const path = rows.flatMap((row, y0) => [...row].map((dot, x) => (dot === '1' ? `M${x + 4} ${y0 + 4}h1v1h-1z` : ''))).join('');
  return <svg role="img" aria-label={label} viewBox={`0 0 ${size} ${size}`} width={180} height={180} shapeRendering="crispEdges"><rect width={size} height={size} fill="#fff" /><path d={path} fill="#000" /></svg>;
}

const inFours = (code: string): string => code.replace(/(.{4})(?=.)/g, '$1 ');

function Tickets({ b }: Readonly<{ b: Mine }>) {
  return (
    <Box component="ul" aria-label="Tickets" sx={{ listStyle: 'none', m: 0, p: 0, display: 'flex', flexWrap: 'wrap', gap: 2 }}>
      {b.guests.map((g, i) => {
        const name = g.name || `Person ${i + 1}`;
        return (
          <Stack component="li" key={g.code} spacing={0.5} sx={{ alignItems: 'center', width: 200 }}>
            {g.qr && <Qr rows={g.qr} label={`Ticket of ${name}`} />}
            <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{name}</Typography>
            <Typography variant="body2" sx={{ fontFamily: 'monospace' }}>{inFours(g.code)}</Typography>
            {g.came && <Typography variant="body2" color="text.secondary">Used</Typography>}
          </Stack>
        );
      })}
    </Box>
  );
}

function Names({ b, change }: Part) {
  const form = useSchemaForm(y.object({ names: y.array(rules.text(200)).required() }), {
    defaultValues: { names: b.guests.map((g) => g.name) }, onSubmit: async (v) => { await change('names', v); notifySuccess('The names are saved.'); },
  });
  return (
    <Form form={form} label="Who comes">
      <Side>{b.guests.map((_, i) => <FormText key={i} name={`names.${i}`} label={`Name of person ${i + 1}`} />)}</Side>
      <div><FormSubmit>Save the names</FormSubmit></div>
    </Form>
  );
}

function Talk({ b, change }: Part) {
  const form = useSchemaForm(y.object({ text: rules.text(2000).required('Write something first.') }), {
    defaultValues: { text: '' }, onSubmit: async (v) => { await change('say', v); form.reset(); },
  });
  return (
    <Block title="Messages">
      {b.talk.length > 0 && (
        <Stack component="ul" aria-label="Messages so far" spacing={1.5} sx={{ listStyle: 'none', m: 0, p: 0 }}>
          {b.talk.map((m) => (
            <li key={m.at + m.text}>
              <Typography variant="body2" color="text.secondary">{m.from === 'visitor' ? 'You' : m.name}, {when(m.at, b.timeZone)}</Typography>
              <Words>{m.text}</Words>
            </li>
          ))}
        </Stack>
      )}
      <Form form={form} label="Write to us">
        <FormText name="text" label="Your message" multiline minRows={2} required />
        <div><FormSubmit busyLabel="Sending…">Send</FormSubmit></div>
      </Form>
    </Block>
  );
}

function Cancel({ b, change, onClose }: DialogPart) {
  const { facts, money } = useVisit();
  const form = useSchemaForm(y.object({ reason: y.string().default(''), note: rules.text(1000) }), {
    defaultValues: { reason: '', note: '' }, onSubmit: async (v) => { await change('cancel', v); onClose(); },
  });
  const paid = b.paid - b.refunded;
  return (
    <FormDialog title="Cancel your booking?" description={paid > 0 ? `You get ${money(b.back)} of ${money(paid)} back.` : 'You have paid nothing, so there is nothing to give back.'} submitLabel="Cancel the booking" busyLabel="Cancelling…" danger form={form} onClose={onClose}>
      {facts.cancelReasons.length > 0 && <FormSelect name="reason" label="Why?" none="I would rather not say" options={facts.cancelReasons} />}
      <FormText name="note" label="Anything to add?" multiline minRows={2} />
    </FormDialog>
  );
}

function Move({ b, change, onClose }: DialogPart) {
  const { api, facts, money } = useVisit();
  const list = useApi<EventList>(b.event ? `${api}/events` : null);
  const service = facts.services.find((s) => s.id === b.service);
  const events: FormOption[] = (list.data?.events ?? []).filter((e) => e.id !== b.event && e.open && e.left >= b.guests.length).map((e) => ({ value: e.id, label: `${e.title}, ${when(e.startsAt, e.timeZone)}` }));
  const any = y.string().default('');
  const form = useSchemaForm(y.object({ event: b.event ? any.required('Choose an event.') : any, start: b.event ? any : any.required('Choose a time.'), with: any }), {
    defaultValues: { start: '', with: '', event: '' }, onSubmit: async (v) => { await change('move', v); notifySuccess('Your booking is moved.'); onClose(); },
  });
  const person = form.watch('with');
  const query = (from: string) => new URLSearchParams({ service: b.service, from, days: '7', guests: String(b.guests.length), with: person, minutes: String((Date.parse(b.endsAt) - Date.parse(b.startsAt)) / 60_000) }).toString();
  return (
    <FormDialog title="Move your booking" description="The price stays the same." submitLabel="Move" busyLabel="Moving…" maxWidth="md" form={form} onClose={onClose}>
      {b.event ? <FormSelect name="event" label="To this event" required options={events} hint={list.data && events.length === 0 ? 'There is no other event with room for you.' : undefined} /> : (
        <>
          {service && service.people.length > 1 && <FormSelect name="with" label="With" none="Whoever is free" options={service.people.map((p) => ({ value: p.id, label: p.name }))} onChange={() => form.setValue('start', '')} />}
          <FormSlots key={person} name="start" money={money} until={service?.until} path={(from) => withQuery(`${api}/slots`, query(from))} />
        </>
      )}
    </FormDialog>
  );
}

/** How things stand, in one sentence. */
function Status({ b }: Readonly<{ b: Mine }>) {
  const { money } = useVisit();
  if (b.status === 'cancelled') return <Alert severity="warning">This booking is cancelled. {b.cancelNote}{b.refundDue > 0 && ` You get ${money(b.refundDue)} back.`}</Alert>;
  if (b.status === 'completed') return <Alert severity="info">This was on {when(b.startsAt, b.timeZone)}. Thank you for coming.</Alert>;
  if (b.status === 'no-show') return <Alert severity="info">We did not see you on {when(b.startsAt, b.timeZone)}.</Alert>;
  if (b.waitTeam) return <Alert severity="info">We have your request and answer by email.</Alert>;
  if (b.status === 'pending') return <Alert severity="warning">Pay {money(b.owed)}{b.holdUntil && ` by ${when(b.holdUntil, b.timeZone)}`} to keep your place.</Alert>;
  return <Alert severity="success">Your booking is confirmed. We sent everything to {b.email}.</Alert>;
}

/** The key of a booking while its visitor is away to pay: the gateway sends them back without it. */
const AWAY = 'booking-to-pay';

function Pay({ b, change }: Part) {
  const { money } = useVisit();
  const [busy, setBusy] = useState(false);
  const { on, status } = b.payPage;
  const owed = b.price - (b.paid - b.refunded);
  const open = b.status === 'pending' || b.status === 'confirmed';
  const online = async () => {
    setBusy(true);
    try {
      const { payPage } = await change('pay', {});
      if (payPage.url) {
        sessionStorage.setItem(AWAY, window.location.hash.slice(1));
        browser.leave(payPage.url);
      }
    } catch (error) {
      notifyError(errorMessage(error));
    }
    setBusy(false);
  };
  return (
    <Block title="Payment">
      <KeyValues items={[['Price', money(b.price)], ['Cleaning fee in it', b.fee > 0 && money(b.fee)], ['Discount', b.discount > 0 && money(b.discount)], ['Paid', money(b.paid)], ['Given back', b.refunded > 0 && money(b.refunded)]]} />
      {open && owed > 0 && !b.waitTeam && (
        <>
          {on && <div><Button variant="contained" color="inherit" disabled={busy} onClick={() => void online()}>{busy ? 'Opening the payment page…' : `Pay ${money(b.owed)} online`}</Button></div>}
          {on && status === 'waiting' && <Alert severity="info">The payment page is being made. Press the button again in a moment.</Alert>}
          {on && status === 'failed' && <Alert severity="warning">Online payment did not open. {b.payLink ? 'Use the link below.' : 'Try again, or contact us.'}</Alert>}
          {(b.payNote || !on) && <Words>{b.payNote || 'Pay at your visit.'}</Words>}
          {b.payLink && (!on || status === 'failed') && <div><Button variant="contained" color="inherit" href={b.payLink} target="_blank" rel="noopener noreferrer">Pay {money(b.owed || owed)}</Button></div>}
        </>
      )}
    </Block>
  );
}

function Open({ b, change, file }: Part & Readonly<{ file: (path: string, name: string) => void }>) {
  const { placeOf } = useVisit();
  const [asking, setAsking] = useState<'cancel' | 'move' | null>(null);
  const place = placeOf(b.place);
  const sure = b.status === 'confirmed' || b.status === 'completed';
  const close = () => setAsking(null);
  return (
    <>
      <Title sub={`${longDay(b.startsAt, b.timeZone)}, ${span(b.startsAt, b.endsAt, b.timeZone)} (${b.timeZone})`}>{b.what}</Title>
      <Status b={b} />
      <Block title={`Booking ${b.number}`}>
        <KeyValues items={[['Name', b.name], ['Ticket', b.ticketType], ['People', people(b.guests.length)], ['With', b.with], ['Join online', b.link && <Link key="link" href={b.link} target="_blank" rel="noopener noreferrer">{b.link}</Link>]]} />
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {sure && <Button color="inherit" variant="outlined" onClick={() => file('my/tickets', `${b.number}.pdf`)}>Tickets as PDF</Button>}
          {b.status !== 'cancelled' && <Button color="inherit" variant="outlined" onClick={() => file('my/calendar', `${b.number}.ics`)}>Add to my calendar</Button>}
          {b.canMove && <Button color="inherit" variant="outlined" onClick={() => setAsking('move')}>Move</Button>}
          {b.canCancel && <Button color="error" variant="outlined" onClick={() => setAsking('cancel')}>Cancel</Button>}
        </Stack>
      </Block>
      {sure && <Block title="Your tickets"><Typography variant="body2">Show one for each person at the door.</Typography><Tickets b={b} /></Block>}
      {b.status !== 'cancelled' && b.guests.length > 1 && <Block title="Who comes"><Names b={b} change={change} /></Block>}
      {b.price > 0 && <Pay b={b} change={change} />}
      {b.prepare && <Block title="Good to know"><Words>{b.prepare}</Words></Block>}
      {place && <Block title="Where"><PlaceText place={place} full /></Block>}
      <Block title="Moving and cancelling"><Rules policy={b.policy} /></Block>
      <Talk b={b} change={change} />
      {asking === 'cancel' && <Cancel b={b} change={change} onClose={close} />}
      {asking === 'move' && <Move b={b} change={change} onClose={close} />}
    </>
  );
}

export function MyBooking() {
  const { api } = useVisit();
  const { hash, search } = useLocation();
  const paid = new URLSearchParams(search).has('paid');
  const key = hash.slice(1) || (paid && sessionStorage.getItem(AWAY)) || '';
  const [b, setB] = useState<Mine | null>(null);
  const [problem, setProblem] = useState('');
  const load = useCallback(() => {
    setProblem('');
    withKey<Mine>(`${api}/my`, key).then(setB, (error: unknown) => setProblem(errorMessage(error)));
  }, [api, key]);
  useEffect(() => { if (key) load(); }, [key, load]);
  if (!key && paid) return <Note text="Thank you. We write to you as soon as your payment arrives. You can close this page." />;
  if (!key) return <Note text="Open your booking with the link in our message to you." />;
  if (problem) return <Alert severity="error" action={<Button color="inherit" onClick={load}>Try again</Button>}>{problem}</Alert>;
  if (!b) return <Loading />;
  const change = async (step: string, body: object) => {
    const after = await withKey<Mine>(`${api}/my/${step}`, key, body);
    setB(after);
    return after;
  };
  return (
    <>
      {paid && b.owed > 0 && b.status === 'pending' && <Alert severity="info" action={<Button color="inherit" onClick={load}>Check again</Button>}>If you have paid, it takes a moment until we hear of it.</Alert>}
      <Open
        key={b.number} b={b} change={change}
        file={(path, name) => void fileWithKey(`${api}/${path}`, key).then((blob) => downloadBlob(blob, name), (error: unknown) => notifyError(errorMessage(error)))}
      />
    </>
  );
}
