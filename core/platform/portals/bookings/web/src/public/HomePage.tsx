/** What can be booked: the services, and the events to come. */
import { dates, Loading, Problem, useApi, useDebounced, withQuery, type FormOption } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { free, length, Side, when } from '../common.tsx';
import { Follow } from './Follow.tsx';
import { useVisit, type EventCard, type EventList, type Service } from './page.ts';
import { Block, FactLine, Note, PlaceText, Title, Words, type Fact } from './parts.tsx';

type Tell = (amount: number) => string;

function servicePrice(s: Service, tell: Tell): string {
  if (s.price <= 0) return s.fee > 0 ? '' : 'Free';
  return [tell(s.price), s.lengths.length > 0 && 'an hour', s.perPerson && 'per person'].filter(Boolean).join(' ');
}
export const serviceFacts = (s: Service, tell: Tell): Fact[] => [s.lengths.length > 1 ? `${length(s.lengths[0]!)} to ${length(s.lengths.at(-1)!)}` : length(s.duration), servicePrice(s, tell), s.fee > 0 && `${tell(s.fee)} cleaning fee`, s.online && 'online'];

function places(e: EventCard): string {
  if (!e.open) return 'booking is closed';
  return e.left > 0 ? `${e.left} ${e.left === 1 ? 'place' : 'places'} left` : 'full, with a waiting list';
}
/** One price, or where the prices of its tickets begin. */
const eventPrice = (e: EventCard, tell: Tell): string => (e.types.some((t) => t.price !== e.price) ? `from ${tell(e.price)}` : free(e.price, tell));
export const eventFacts = (e: EventCard, where: string | undefined, tell: Tell): Fact[] => [where, e.leader && `with ${e.leader}`, eventPrice(e, tell), places(e)];

const short = (text: string): string => (text.length > 140 ? `${text.slice(0, 140).trimEnd()}…` : text);

/** One thing to book: its picture, what it is, and the way to its page. */
function Tile({ to, name, image, facts, text, call }: Readonly<{ to: string; name: string; image: string | null; facts: Fact[]; text: string; call: string }>) {
  const { picture } = useVisit();
  return (
    <Stack component="li" sx={{ border: 1, borderColor: 'divider', borderRadius: 'var(--corner)', overflow: 'hidden', bgcolor: 'background.paper' }}>
      {image && <Box component="img" src={picture(image)} alt="" loading="lazy" sx={{ width: '100%', aspectRatio: '16 / 9', objectFit: 'cover' }} />}
      <Stack spacing={1} sx={{ p: 2, flexGrow: 1 }}>
        <Typography variant="h3" sx={{ overflowWrap: 'anywhere' }}>{name}</Typography>
        <FactLine of={facts} />
        <Typography variant="body2" sx={{ flexGrow: 1, overflowWrap: 'anywhere' }}>{short(text)}</Typography>
        <Button component={Link} to={to} variant="contained" color="inherit" aria-label={`${call}: ${name}`} sx={{ alignSelf: 'flex-start' }}>{call}</Button>
      </Stack>
    </Stack>
  );
}

const Tiles = ({ label, children }: Readonly<{ label: string; children: ReactNode }>) => (
  <Box component="ul" aria-label={label} sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 260px), 1fr))' }}>{children}</Box>
);

function Services() {
  const { facts, listed } = useVisit();
  const known = [...facts.serviceCategories, { value: '', label: 'More' }];
  const of = (s: Service) => (known.some((c) => c.value === s.category) ? s.category : '');
  const groups = known.map((c) => ({ ...c, services: facts.services.filter((s) => of(s) === c.value) })).filter((g) => g.services.length > 0);
  return (
    <Block title="Book a time">
      {groups.map((g) => (
        <div key={g.value}>
          {groups.length > 1 && <Typography sx={{ fontWeight: 600, mb: 1 }}>{g.label}</Typography>}
          <Tiles label={g.label}>{g.services.map((s) => <Tile key={s.id} to={`/s/${s.id}`} name={s.name} image={s.image} facts={serviceFacts(s, listed)} text={s.description} call="Choose a time" />)}</Tiles>
        </div>
      ))}
    </Block>
  );
}

const shrink = { inputLabel: { shrink: true } };

function Pick({ label, value, options, onChange }: Readonly<{ label: string; value: string; options: FormOption[]; onChange: (value: string) => void }>) {
  return (
    <TextField select label={label} value={value} onChange={(e) => onChange(e.target.value)} slotProps={{ ...shrink, select: { displayEmpty: true } }}>
      <MenuItem value="">All</MenuItem>
      {options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
}

/** Keeps the coming events in somebody's own calendar, which reads them again by itself. */
function Subscribe() {
  const { api } = useVisit();
  const feed = `webcal://${window.location.host}${api}/events.ics`;
  return (
    <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
      <Typography variant="body2">Have all coming events in your own calendar, always up to date:</Typography>
      <Button color="inherit" variant="outlined" href={feed}>Apple or Outlook</Button>
      <Button color="inherit" variant="outlined" href={`https://calendar.google.com/calendar/r?cid=${encodeURIComponent(feed)}`} target="_blank" rel="noopener noreferrer">Google Calendar</Button>
    </Stack>
  );
}

const ALL = { q: '', category: '', place: '', from: '', until: '' };

function Events() {
  const { api, facts, listed, placeOf } = useVisit();
  const [filter, setFilter] = useState(ALL);
  const [page, setPage] = useState(1);
  const set = (change: Partial<typeof ALL>) => { setFilter({ ...filter, ...change }); setPage(1); };
  const asked = useDebounced(filter, 300);
  const query = new URLSearchParams(Object.entries({ ...asked, page: page > 1 ? String(page) : '' }).filter(([, v]) => v));
  const { data, error, reload } = useApi<EventList>(withQuery(`${api}/events`, query.toString()));
  if (data?.total === 0 && filter === ALL) return null;
  const pages = data ? Math.ceil(data.total / data.pageSize) : 1;
  const day = (key: 'from' | 'until', label: string) => (
    <TextField type="date" label={label} value={filter[key]} onChange={(e) => set({ [key]: e.target.value })} slotProps={{ ...shrink, htmlInput: { min: dates.todayKey() } }} />
  );
  return (
    <Block title="Events and classes">
      <Side columns={3}>
        <TextField type="search" label="Search" value={filter.q} onChange={(e) => set({ q: e.target.value })} />
        {facts.eventCategories.length > 0 && <Pick label="Category" value={filter.category} options={facts.eventCategories} onChange={(category) => set({ category })} />}
        {facts.places.length > 1 && <Pick label="Place" value={filter.place} options={facts.places.map((p) => ({ value: p.id, label: p.name }))} onChange={(place) => set({ place })} />}
        {day('from', 'From')}
        {day('until', 'Until')}
      </Side>
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data?.total === 0 && <Note text="No event fits. Try other words or days." />}
      {data && data.total > 0 && (
        <Tiles label="Events">
          {data.events.map((e) => <Tile key={e.id} to={`/e/${e.id}`} name={e.title} image={e.image} facts={[when(e.startsAt, e.timeZone), ...eventFacts(e, placeOf(e.place)?.name, listed)]} text={e.description} call="See it" />)}
        </Tiles>
      )}
      {pages > 1 && (
        <Stack direction="row" component="nav" aria-label="Pages of events" sx={{ gap: 1, alignItems: 'center' }}>
          <Button color="inherit" variant="outlined" disabled={page === 1} onClick={() => setPage(page - 1)}>Earlier</Button>
          <span>{page} of {pages}</span>
          <Button color="inherit" variant="outlined" disabled={page >= pages} onClick={() => setPage(page + 1)}>Later</Button>
        </Stack>
      )}
      {data && <Subscribe />}
    </Block>
  );
}

export function HomePage() {
  const { facts } = useVisit();
  return (
    <>
      <Title>{facts.headline || `Book with ${facts.name}`}</Title>
      <Words>{facts.about}</Words>
      {facts.services.length > 0 && <Services />}
      <Events />
      <Follow />
      {facts.places.length > 0 && <Block title="Where we are"><Side>{facts.places.map((p) => <PlaceText key={p.id} place={p} />)}</Side></Block>}
    </>
  );
}
