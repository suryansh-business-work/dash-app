/** The diary: a day of a branch, a column for each team member with the hours they work and what they are booked for. */
import { ActionButton, Empty, Loaded, Page, Picker, ScrollBox, tokens, useApi, useDesk, useOptions, usePolling } from '@dashapp/platform-ui';
import ChevronLeft from '@mui/icons-material/ChevronLeft';
import ChevronRight from '@mui/icons-material/ChevronRight';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import type { DayAppointment, DayPage, DayStaff, Line } from './api.ts';
import { BookForm } from './BookForm.tsx';
import { clock, dayAfter, dayOf } from './common.tsx';

const HOUR = 3_600_000;
/** Pixels of an hour: a quarter of an hour still holds a line of text. */
const TALL = 88;

const COLOURS: Readonly<Record<string, string>> = { booked: tokens.accent, confirmed: tokens.accent, arrived: tokens.warning, 'in-service': tokens.warning, done: tokens.success };

/** The first and last whole hour a day shows: everyone's hours and everything booked. */
export function span(page: DayPage): [number, number] {
  const moments = [...page.staff.flatMap((s) => s.hours ?? []), ...page.appointments.flatMap((a) => [a.startsAt, a.endsAt])].map((iso) => new Date(iso).getTime());
  if (moments.length === 0) return [0, 0];
  return [Math.floor(Math.min(...moments) / HOUR) * HOUR, Math.ceil(Math.max(...moments) / HOUR) * HOUR];
}

function Block({ line, of, top, onOpen }: Readonly<{ line: Line; of: DayAppointment; top: (iso: string) => number; onOpen: () => void }>) {
  const label = `${clock(line.startsAt)} ${of.clientName}, ${line.what}, ${of.status}`;
  return (
    <Box
      component="button" type="button" aria-label={label} title={label} onClick={onOpen}
      sx={{
        all: 'unset', boxSizing: 'border-box', position: 'absolute', left: 4, right: 4, top: top(line.startsAt), height: Math.max(top(line.endsAt) - top(line.startsAt) - 2, 20), overflow: 'hidden', cursor: 'pointer',
        px: 1, borderRadius: 1, borderLeft: `4px solid ${COLOURS[of.status]}`, bgcolor: tokens.raised, fontSize: '0.8125rem', lineHeight: 1.45, '&:hover': { bgcolor: tokens.hover }, '&:focus-visible': { outline: `2px solid ${tokens.focus}` },
      }}
    >
      <Box component="span" sx={{ fontWeight: 650 }}>{clock(line.startsAt)} {of.clientName}</Box> {line.what}
    </Box>
  );
}

function Person({ who, page, from, until, onOpen }: Readonly<{ who: DayStaff; page: DayPage; from: number; until: number; onOpen: (id: string) => void }>) {
  const top = (iso: string) => ((new Date(iso).getTime() - from) / HOUR) * TALL;
  const mine = page.appointments.flatMap((of) => of.lines.filter((line) => line.staff === who.id && line.status !== 'cancelled').map((line) => ({ of, line })));
  return (
    <Box role="group" aria-label={who.name} sx={{ flex: '1 0 160px', borderLeft: 1, borderColor: 'divider' }}>
      <Box sx={{ px: 1, py: 0.5, height: 48 }}>
        <Typography variant="body2" sx={{ fontWeight: 650 }}>{who.name}</Typography>
        <Typography variant="caption" color="text.secondary">{who.hours ? who.level : 'Off today'}</Typography>
      </Box>
      <Box sx={{ position: 'relative', height: ((until - from) / HOUR) * TALL, backgroundImage: `repeating-linear-gradient(${tokens.border} 0 1px, transparent 1px ${TALL}px)` }}>
        {who.hours && <Box aria-hidden sx={{ position: 'absolute', left: 0, right: 0, top: top(who.hours[0]), height: top(who.hours[1]) - top(who.hours[0]), bgcolor: 'action.hover' }} />}
        {mine.map(({ of, line }) => <Block key={line.id} line={line} of={of} top={top} onOpen={() => onOpen(of.id)} />)}
      </Box>
    </Box>
  );
}

function Day({ page, onOpen }: Readonly<{ page: DayPage; onOpen: (id: string) => void }>) {
  const [from, until] = span(page);
  if (page.staff.length === 0 || from === until) return <Empty>Nobody works on this day.</Empty>;
  const hours = Array.from({ length: (until - from) / HOUR }, (_, i) => new Date(from + i * HOUR).toISOString());
  return (
    <ScrollBox label="Diary">
      <Stack direction="row" sx={{ minWidth: 'max-content' }}>
        <Box aria-hidden sx={{ width: 56, pt: 6 }}>
          {hours.map((h) => <Typography key={h} variant="caption" component="div" color="text.secondary" sx={{ height: TALL }}>{clock(h)}</Typography>)}
        </Box>
        {page.staff.map((who) => <Person key={who.id} who={who} page={page} from={from} until={until} onOpen={onOpen} />)}
      </Stack>
    </ScrollBox>
  );
}

export function Diary({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('diary');
  const branches = useOptions('branches');
  const day = desk.query.get('day') ?? dayOf(new Date());
  const branch = desk.query.get('branch') ?? branches[0]?.value ?? '';
  const state = useApi<DayPage>(desk.api('diary', { day, branch }));
  // Two people at the desk see each other's bookings.
  usePolling(state.reload, { intervalMs: 30_000 });
  const show = (d: string, b = branch) => desk.go(`?day=${d}&branch=${b}`);
  if (desk.parts[0] === 'new') {
    return (
      <Page title="New appointment" actions={<Button color="inherit" onClick={() => show(day)}>Back to the diary</Button>}>
        <BookForm branch={branch} day={day} onDone={(id) => desk.open('appointments', `/${id}`)} />
      </Page>
    );
  }
  return (
    <Page title={title} actions={<ActionButton label="New appointment" onClick={() => desk.go(`/new?day=${day}&branch=${branch}`)} />}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Picker label="Branch" value={branch} options={branches} onChange={(b) => show(day, b)} />
        <IconButton aria-label="Day before" onClick={() => show(dayAfter(day, -1))}><ChevronLeft /></IconButton>
        <TextField size="small" type="date" label="Day" value={day} onChange={(e) => e.target.value && show(e.target.value)} slotProps={{ inputLabel: { shrink: true } }} />
        <IconButton aria-label="Day after" onClick={() => show(dayAfter(day, 1))}><ChevronRight /></IconButton>
        <Button color="inherit" onClick={() => show(dayOf(new Date()))}>Today</Button>
      </Stack>
      <Loaded state={state}>{(page) => <Day page={page} onOpen={(id) => desk.open('appointments', `/${id}`)} />}</Loaded>
    </Page>
  );
}
