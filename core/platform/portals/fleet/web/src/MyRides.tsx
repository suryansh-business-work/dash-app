/** The rider's own page, for a phone: on duty or off, offers, and the stops one after another. While it is open and the rider is on duty, it says where they are. */
import { act, Card, clock, Empty, formatMoney, KeyValues, Loaded, Page, send, Side, Stat, StatusChip, useApi, useDesk, usePolling, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import type { NoRide, Offer, Ride, RideJob } from './api.ts';
import { Choice, DoneDialog, FailDialog, num, proofOf, text, wayTo, type Finish } from './common.tsx';

type Post = (path: string, body: object, done: string) => Promise<boolean>;

/** Where this phone is; nothing when it does not say. */
export const whereAmI = () => new Promise<{ lat: number; lng: number } | null>((tell) => {
  if (!navigator.geolocation) tell(null);
  else navigator.geolocation.getCurrentPosition((p) => tell({ lat: p.coords.latitude, lng: p.coords.longitude }), () => tell(null), { enableHighAccuracy: true, timeout: 10_000, maximumAge: 10_000 });
});

function Asked({ offer, post }: Readonly<{ offer: Offer; post: Post }>) {
  const say = (yes: boolean, done: string) => void post(`offers/${offer.id}`, { yes }, done);
  return (
    <Card title={`Will you bring ${offer.number}?`} action={<StatusChip label={`Until ${clock(offer.until)}`} tone="warn" />}>
      <Stack spacing={2}>
        <KeyValues items={[['You earn', formatMoney(offer.pay)], ['To the pickup', `${offer.away} km`], ['The way', `${offer.km} km`], ['Collect', formatMoney(offer.cod)]]} />
        {offer.stops.map((s, i) => <Typography key={`${i}-${s.name}`}>{s.kind === 'pickup' ? 'Pick up at' : 'Deliver to'} {s.name}, {s.address}</Typography>)}
        <Stack direction="row" spacing={1}><Button variant="contained" size="large" onClick={() => say(true, 'It is yours.')}>Yes</Button><Button size="large" color="inherit" onClick={() => say(false, 'Somebody else is asked.')}>No</Button></Stack>
      </Stack>
    </Card>
  );
}

function Next({ stop, rule, post }: Readonly<{ stop: PortalRecord; rule: string; post: Post }>) {
  const [ask, setAsk] = useState<'' | 'done' | 'failed'>('');
  const pickup = stop.values.kind === 'pickup';
  const finish: Finish = (s, body, done) => post(`stops/${s.id}`, body, done);
  return (
    <Stack spacing={1.5}>
      <Typography variant="h3">{pickup ? 'Pick up at' : 'Deliver to'} {text(stop, 'name')}</Typography>
      <Typography>{text(stop, 'address')}</Typography>
      {stop.values.note ? <Typography color="text.secondary">{text(stop, 'note')}</Typography> : null}
      {num(stop, 'cod') > 0 && <Typography sx={{ fontWeight: 650 }}>Collect {formatMoney(num(stop, 'cod'))}</Typography>}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button variant="outlined" href={wayTo(stop)} target="_blank" rel="noreferrer">Show me the way</Button>
        {stop.values.phone ? <Button variant="outlined" href={`tel:${text(stop, 'phone')}`}>Call</Button> : null}
        {stop.values.status === 'waiting' && <Button variant="outlined" color="inherit" onClick={() => void post(`stops/${stop.id}/arrive`, {}, 'You are there.')}>I am there</Button>}
      </Stack>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button variant="contained" size="large" onClick={() => { if (pickup) void finish(stop, { status: 'done' }, 'You have it.'); else setAsk('done'); }}>{pickup ? 'I have it' : 'It is delivered'}</Button>
        <Button size="large" color="error" onClick={() => setAsk('failed')}>It failed</Button>
      </Stack>
      {ask === 'done' && <DoneDialog stop={stop} proof={proofOf(stop, rule)} finish={finish} onClose={() => setAsk('')} />}
      {ask === 'failed' && <FailDialog stop={stop} finish={finish} onClose={() => setAsk('')} />}
    </Stack>
  );
}

function Job({ job, rule, post }: Readonly<{ job: RideJob; rule: string; post: Post }>) {
  const next = job.stops.find((s) => ['waiting', 'arrived'].includes(text(s, 'status')));
  return (
    <Card title={job.number} action={<Choice value={job.status} />}>
      <Stack spacing={2}>
        {!job.ready && job.status === 'assigned' && <StatusChip label="Not packed yet" tone="warn" />}
        {job.note && <Typography sx={{ whiteSpace: 'pre-line' }}>{job.note}</Typography>}
        {next && <Next key={next.id} stop={next} rule={rule} post={post} />}
        {job.stops.length > 2 && <Typography color="text.secondary">{job.stops.filter((s) => s !== next && ['waiting', 'arrived'].includes(text(s, 'status'))).map((s) => text(s, 'name')).join(', ')}</Typography>}
      </Stack>
    </Card>
  );
}

function Day({ ride, reload }: Readonly<{ ride: Ride; reload: () => void }>) {
  const { api } = useDesk('ride');
  const on = ride.rider.duty === 'on';
  const post: Post = async (path, body, done) => {
    const worked = await act(() => send('POST', api(`ride/${path}`), body), done);
    if (worked) reload();
    return worked;
  };
  const place = api('ride/place');
  useEffect(() => {
    if (!on) return;
    const tell = async () => {
      const at = await whereAmI();
      // A moment without network is no news to the rider; the next one comes soon.
      if (at) await send('POST', place, at).catch(() => {});
    };
    void tell();
    const timer = setInterval(() => void tell(), 20_000);
    return () => clearInterval(timer);
  }, [on, place]);
  const duty = async () => { await post('duty', { on: !on, ...(on ? {} : await whereAmI()) }, on ? 'You are off duty.' : 'You are on duty.'); };
  return (
    <>
      <Stack direction="row" sx={{ gap: 2, alignItems: 'center', flexWrap: 'wrap' }}>
        <Choice module="riders" field="duty" value={ride.rider.duty} />
        <Button variant={on ? 'outlined' : 'contained'} size="large" onClick={() => void duty()}>{on ? 'Go off duty' : 'Go on duty'}</Button>
      </Stack>
      <Side columns={3}><Stat label="Earned today" value={formatMoney(ride.today)} /><Stat label="To be paid" value={formatMoney(ride.open)} /><Stat label="Cash you hold" value={formatMoney(ride.rider.cash)} /></Side>
      {ride.offers.map((o) => <Asked key={o.id} offer={o} post={post} />)}
      {ride.jobs.map((j) => <Job key={j.id} job={j} rule={ride.proof} post={post} />)}
      {ride.jobs.length + ride.offers.length === 0 && <Empty>{on ? 'No jobs now. Keep this page open; offers show here by themselves.' : 'Go on duty to get jobs.'}</Empty>}
    </>
  );
}

export function MyRides({ title }: Readonly<{ title: string }>) {
  const { api, open } = useDesk('ride');
  const state = useApi<Ride | NoRide>(api('ride'));
  usePolling(state.reload, { intervalMs: 8000 });
  return (
    <Page title={title}>
      <Loaded state={state}>
        {(ride) => (ride.rider
          ? <Day ride={ride} reload={state.reload} />
          : <Empty>You are not on the list of riders. An owner or admin adds you with the email you sign in with. <Link component="button" onClick={() => open('riders')}>Open the list of riders</Link></Empty>)}
      </Loaded>
    </Page>
  );
}
