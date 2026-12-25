/** One service with its free times, and one event with its places or its waiting list. */
import { Loading, request, useApi, withQuery } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Avatar from '@mui/material/Avatar';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { Link, useLocation, useParams } from 'react-router-dom';
import type { Slot } from '../api.ts';
import { free, length, longDay, people, span, when } from '../common.tsx';
import { SlotPicker } from '../SlotPicker.tsx';
import { BookForm, type KeptPlace } from './BookForm.tsx';
import { Follow } from './Follow.tsx';
import { eventFacts, serviceFacts } from './HomePage.tsx';
import { useVisit, withKey, type EventFacts, type Offer, type Person, type Service, type TicketKind } from './page.ts';
import { Block, FactLine, Note, PlaceText, Title, WithEmail, Words } from './parts.tsx';

const WHY = 'We send a code to your address, so that your booking reaches you and nobody books in your name.';

const ANSWER = 'We look at each request and answer by email.';

/** Counts one look at a page in each visit: the business sees how often it is opened, and nothing about who looked. */
function useSeen(kind: 'event' | 'service', id: string | undefined) {
  const { api } = useVisit();
  useEffect(() => {
    const once = `seen:${kind}/${id}`;
    if (!id || sessionStorage.getItem(once)) return;
    sessionStorage.setItem(once, '1');
    // A look that is not counted harms nobody.
    request(`${api}/view`, { method: 'POST', body: { kind, id } }).catch(() => undefined);
  }, [api, kind, id]);
}

const Guests = ({ most, value, onChange }: Readonly<{ most: number; value: number; onChange: (n: number) => void }>) => (most > 1 ? (
  <TextField select label="How many people?" value={value} onChange={(e) => onChange(Number(e.target.value))} sx={{ maxWidth: 240 }}>
    {Array.from({ length: most }, (_, i) => <MenuItem key={i} value={i + 1}>{people(i + 1)}</MenuItem>)}
  </TextField>
) : null);

function Picture({ image, credit = '' }: Readonly<{ image: string | null; credit?: string }>) {
  const { picture } = useVisit();
  if (!image) return null;
  const shown = <Box component="img" src={picture(image)} alt="" sx={{ width: '100%', maxHeight: 360, objectFit: 'cover', borderRadius: 'var(--corner)' }} />;
  return credit ? <Box component="figure" sx={{ m: 0 }}>{shown}<Typography component="figcaption" variant="caption" color="text.secondary">Photo: {credit}</Typography></Box> : shown;
}

const ANYBODY: Person = { id: '', name: 'Whoever is free', title: '', bio: '', photo: null };

function Team({ all, value, onChange }: Readonly<{ all: Person[]; value: string; onChange: (id: string) => void }>) {
  const { picture } = useVisit();
  return (
    <Stack component="fieldset" sx={{ border: 0, p: 0, m: 0 }}>
      <Typography component="legend" variant="subtitle2" sx={{ mb: 1 }}>With whom?</Typography>
      <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 220px), 1fr))' }}>
        {[ANYBODY, ...all].map((p) => (
          <Button
            key={p.id} color="inherit" variant={p.id === value ? 'contained' : 'outlined'} aria-pressed={p.id === value} onClick={() => onChange(p.id)}
            sx={{ justifyContent: 'flex-start', textAlign: 'left', gap: 1.25, minHeight: 52 }}
          >
            {p.photo && <Avatar src={picture(p.photo)} alt="" />}
            <span>{p.name}{p.title && <Typography component="span" variant="caption" sx={{ display: 'block', color: 'inherit' }}>{p.title}</Typography>}</span>
          </Button>
        ))}
      </Box>
      <Words>{[ANYBODY, ...all].find((p) => p.id === value)!.bio}</Words>
    </Stack>
  );
}

/** How long, where the visitor chooses. */
const Length = ({ all, value, onChange }: Readonly<{ all: number[]; value: number; onChange: (minutes: number) => void }>) => (all.length > 0 ? (
  <TextField select label="How long?" value={value} onChange={(e) => onChange(Number(e.target.value))} sx={{ maxWidth: 240 }}>
    {all.map((n) => <MenuItem key={n} value={n}>{length(n)}</MenuItem>)}
  </TextField>
) : null);

function BookService({ s }: Readonly<{ s: Service }>) {
  const { api, listed, placeOf } = useVisit();
  useSeen('service', s.id);
  const [guests, setGuests] = useState(1);
  const [person, setPerson] = useState('');
  const [minutes, setMinutes] = useState(s.lengths[0] ?? 0);
  const [slot, setSlot] = useState<Slot | null>(null);
  const place = placeOf(s.place);
  const query = (from: string) => new URLSearchParams({ service: s.id, from, days: '7', guests: String(guests), with: person, ...(minutes > 0 && { minutes: String(minutes) }) }).toString();
  return (
    <>
      <Title sub={serviceFacts(s, listed).filter(Boolean).join(' · ')}>{s.name}</Title>
      <Picture image={s.image} />
      <Words>{s.description}</Words>
      {s.approval && <Note text={ANSWER} />}
      <Block title="When">
        {/* More people, somebody else, or a longer visit have other free times. */}
        <Length all={s.lengths} value={minutes} onChange={(n) => { setMinutes(n); setSlot(null); }} />
        <Guests most={s.maxGuests} value={guests} onChange={(n) => { setGuests(n); setSlot(null); }} />
        {s.people.length > 1 && <Team all={s.people} value={person} onChange={(id) => { setPerson(id); setSlot(null); }} />}
        <SlotPicker key={`${guests}/${person}/${minutes}`} details money={listed} value={slot?.start ?? ''} until={s.until} onPick={setSlot} path={(from) => withQuery(`${api}/slots`, query(from))} />
      </Block>
      {slot && (
        <Block title="Your details">
          <Typography role="status">You chose <strong>{when(slot.start, s.timeZone)}</strong>{minutes > 0 && ` for ${length(minutes)}`}.</Typography>
          <WithEmail why={WHY}>
            {({ proof }) => <BookForm key={guests} proof={proof} wanted={{ service: s.id, start: slot.start, with: person, ...(minutes > 0 && { minutes }) }} guests={guests} asks={s.questions} policy={s.policy} payment={s.payment} approval={s.approval} invites={Math.max(s.invites, guests - 1)} />}
          </WithEmail>
        </Block>
      )}
      {place && <Block title="Where"><PlaceText place={place} full /></Block>}
    </>
  );
}

export function ServicePage() {
  const { facts } = useVisit();
  const { id } = useParams();
  const service = facts.services.find((s) => s.id === id);
  return service ? <BookService key={id} s={service} /> : <Note text="This cannot be booked any more." />;
}

/** The place somebody from the waiting list was offered, when the address carries its key. `undefined` while it is looked up. */
function useOffer(key: string): KeptPlace | null | undefined {
  const { api } = useVisit();
  const [offer, setOffer] = useState<KeptPlace | null>();
  useEffect(() => {
    if (key) withKey<Offer>(`${api}/offer`, key).then((found) => setOffer({ ...found, key }), () => setOffer(null));
  }, [api, key]);
  return offer;
}

/** The kinds of ticket, each with its price, what is in it and how many are left. */
function Kinds({ all, value, onChange }: Readonly<{ all: TicketKind[]; value: string; onChange: (id: string) => void }>) {
  const { listed } = useVisit();
  return (
    <Stack component="fieldset" sx={{ border: 0, p: 0, m: 0 }}>
      <Typography component="legend" variant="subtitle2" sx={{ mb: 1 }}>Which ticket?</Typography>
      <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 220px), 1fr))' }}>
        {all.map((t) => (
          <Button
            key={t.id} color="inherit" variant={t.id === value ? 'contained' : 'outlined'} aria-pressed={t.id === value} onClick={() => onChange(t.id)}
            sx={{ justifyContent: 'flex-start', alignItems: 'flex-start', textAlign: 'left', minHeight: 52, overflowWrap: 'anywhere' }}
          >
            <span>
              {t.name}, {free(t.price, listed)}
              <Typography component="span" variant="caption" sx={{ display: 'block', color: 'inherit' }}>{t.left > 0 ? `${t.left} left` : 'Sold out, with a waiting list'}</Typography>
              {t.note && <Typography component="span" variant="caption" sx={{ display: 'block', color: 'inherit' }}>{t.note}</Typography>}
            </span>
          </Button>
        ))}
      </Box>
    </Stack>
  );
}

function noRoom(left: number, ticket: TicketKind | undefined): string {
  if (left > 0) return `There is only room for ${people(left)}.`;
  return ticket ? `There are no ${ticket.name} tickets left.` : 'Every place is taken.';
}

function BookEvent({ e, offer }: Readonly<{ e: EventFacts; offer?: KeptPlace }>) {
  const [guests, setGuests] = useState(1);
  const [chosen, setChosen] = useState(() => (e.types.find((t) => t.left > 0) ?? e.types[0])?.id);
  const ticketType = offer ? offer.ticketType : chosen;
  const ticket = e.types.find((t) => t.id === ticketType);
  const left = ticket?.left ?? e.left;
  const n = offer?.guests ?? guests;
  const waits = !offer && n > left;
  const form = (proof: string) => (
    <BookForm key={`${n}/${waits}/${ticketType}`} proof={proof} wanted={{ event: e.id, ...(ticketType && { ticketType }) }} guests={n} asks={e.questions} policy={e.policy} payment={e.payment} approval={e.approval} invites={n - 1} waits={waits} offer={offer} />
  );
  if (offer) return <Block title="Book"><Alert severity="success">We keep {people(n)}{ticket && ` (${ticket.name})`} for you until {when(offer.until, e.timeZone)}.</Alert>{form('')}</Block>;
  return (
    <Block title={waits ? 'Waiting list' : 'Book'}>
      {e.types.length > 0 && <Kinds all={e.types} value={ticketType!} onChange={setChosen} />}
      <Guests most={e.maxGuests} value={guests} onChange={setGuests} />
      {waits && <Typography>{noRoom(left, ticket)} Leave your name, and we write to you when there is room.</Typography>}
      <WithEmail why={WHY}>{({ proof }) => form(proof)}</WithEmail>
    </Block>
  );
}

const CLOSED: Readonly<Record<string, string>> = { cancelled: 'This event was cancelled.', completed: 'This event is over.' };

export function EventPage() {
  const { api, facts, listed, placeOf, wear } = useVisit();
  const { id } = useParams();
  const { hash, pathname } = useLocation();
  const key = hash.slice(1);
  const offer = useOffer(key);
  const { data: e, error } = useApi<EventFacts>(`${api}/events/${id}`);
  useSeen('event', e?.id);
  useEffect(() => { if (e) wear({ path: pathname, colour: e.colour, look: e.look }); }, [e, pathname, wear]);
  if (error) return <Note text="This event is not on the page any more." />;
  if (!e || (key && offer === undefined)) return <Loading />;
  const place = placeOf(e.place);
  const category = facts.eventCategories.find((c) => c.value === e.category)?.label;
  return (
    <>
      <Title sub={`${longDay(e.startsAt, e.timeZone)}, ${span(e.startsAt, e.endsAt, e.timeZone)}`}>{e.title}</Title>
      <FactLine of={[category, ...eventFacts(e, place?.name, listed), e.room, e.interested > 0 && `${people(e.interested)} interested`]} />
      <Picture image={e.image} credit={e.imageCredit} />
      <Words>{e.description}</Words>
      {e.prepare && <Block title="Good to know"><Words>{e.prepare}</Words></Block>}
      {offer === null && <Alert severity="warning">This place was not taken in time and went to somebody else.</Alert>}
      {e.open && e.approval && <Note text={ANSWER} />}
      {e.open ? <BookEvent e={e} offer={offer ?? undefined} /> : <Note text={CLOSED[e.status] ?? 'Booking for this event is closed.'} />}
      {e.status === 'published' && <Follow event={e.id} />}
      {e.otherDates && e.otherDates.length > 0 && (
        <Block title="Other dates">
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            {e.otherDates.map((d) => <Button key={d.id} component={Link} to={`/e/${d.id}`} variant="outlined" color="inherit">{when(d.startsAt, e.timeZone)}</Button>)}
          </Stack>
        </Block>
      )}
      {place && <Block title="Where"><PlaceText place={place} full /></Block>}
    </>
  );
}
