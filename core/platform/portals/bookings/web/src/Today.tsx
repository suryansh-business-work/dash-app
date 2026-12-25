/** The day at a glance: who comes, what waits for the team, and how full the week is. */
import { Card, Stat, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { BookingRow, EventRow, Load, Today as Facts } from './api.ts';
import { Choice, clock, dayText, Line, Lines, Loaded, money, Page, people, useDesk, when } from './common.tsx';

function Visits({ title, empty, list, at = when }: Readonly<{ title: string; empty: string; list: BookingRow[]; at?: (iso: string, zone: string) => string }>) {
  const { go } = useDesk();
  return (
    <Lines title={title} empty={empty}>
      {list.map((b) => (
        <Line
          key={b.id} main={<Link component="button" onClick={() => go(`/${b.id}`)}>{b.name}</Link>}
          detail={[at(b.startsAt, b.timeZone), b.what, people(b.guests), b.with && `with ${b.with}`, b.upiReference && `UPI ${b.upiReference}`, b.refundDue > 0 && `${money(b.refundDue)} to give back`].filter(Boolean).join(' · ')}
          end={<Choice value={b.status} />}
        />
      ))}
    </Lines>
  );
}

function Events({ title, empty, list, tell }: Readonly<{ title: string; empty: string; list: EventRow[]; tell: (e: EventRow) => string }>) {
  const { open } = useDesk();
  return (
    <Lines title={title} empty={empty}>
      {list.map((e) => <Line key={e.id} main={<Link component="button" onClick={() => open('events', `/${e.id}`)}>{e.title}</Link>} detail={tell(e)} />)}
    </Lines>
  );
}

function Fullness({ load }: Readonly<{ load: Load[] }>) {
  return (
    <Card title="How full the next 7 days are">
      {load.length === 0 && <Typography variant="body2" color="text.secondary">Add people and rooms to see it.</Typography>}
      <Stack spacing={1.5}>
        {load.map((l) => {
          const share = l.open > 0 ? Math.min(100, Math.round((l.used / l.open) * 100)) : 0;
          return (
            <div key={l.id}>
              <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 1 }}>
                <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{l.name}</Typography><Typography variant="body2" color="text.secondary">{share}%</Typography>
              </Stack>
              <LinearProgress variant="determinate" value={share} aria-label={`${l.name}: ${share}% booked`} color="inherit" />
            </div>
          );
        })}
      </Stack>
    </Card>
  );
}

function Board({ d }: Readonly<{ d: Facts }>) {
  const { open } = useDesk();
  const guests = d.visits.reduce((n, b) => n + b.guests, 0);
  return (
    <Stack spacing={2}>
      {!d.page && <Alert severity="info" action={<Button color="inherit" onClick={() => open('settings')}>Open the settings</Button>}>Your booking page is not open yet. Visitors cannot book by themselves.</Alert>}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))' }}>
        <Stat label="People today" value={guests} hint={`${d.visits.length} bookings`} />
        <Stat label="Waiting for an answer" value={d.pending.length} />
        <Stat label="To give back" value={money(d.refundsDue)} />
        {d.heldAtRisk > 0 && <Stat label="Paid for events with too few people" value={money(d.heldAtRisk)} hint="Goes back if they are called off" />}
        <Stat label="Bookings in the last 7 days" value={d.lastWeek} hint={`${d.weekBefore} in the 7 days before`} />
      </Box>
      <Box sx={{ display: 'grid', gap: 2, alignItems: 'start', gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' } }}>
        <Visits title="Coming today" empty="Nobody is booked today." list={d.visits} at={clock} />
        <Events title="Events today" empty="No event today." list={d.events} tell={(e) => `${clock(e.startsAt, e.timeZone)} · ${e.booked} of ${e.seats} booked · ${e.attended} came`} />
        <Visits title="Waiting for an answer or a payment" empty="Nothing waits." list={d.pending} />
        {d.upi.length > 0 && <Visits title="UPI payments to check" empty="" list={d.upi} />}
        <Visits title="Money to give back" empty="Nothing to give back." list={d.refunds} />
        <Events title="Too few people so far" empty="Every event has the people it needs." list={d.atRisk} tell={(e) => `${e.booked} of ${e.minGuests} needed (${e.missing} more), decided ${when(e.closesAt, e.timeZone)}${e.held > 0 ? ` · ${money(e.held)} would go back` : ''}${e.shortfall > 0 ? ` · ${money(e.shortfall)} short of its costs` : ''}`} />
        <Fullness load={d.load} />
      </Box>
    </Stack>
  );
}

export function Today({ title }: Readonly<{ title: string }>) {
  const { api, go } = useDesk();
  const state = useApi<Facts>(api('today'));
  return (
    <Page title={title} description={state.data ? dayText(state.data.day) : undefined} actions={<Button variant="contained" color="inherit" onClick={() => go('/new')}>New booking</Button>}>
      <Loaded state={state}>{(d) => <Board d={d} />}</Loaded>
    </Page>
  );
}
