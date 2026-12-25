/** `/invite#<key>`: the visit a guest was invited to, with their own ticket. It shows nothing about the money or the other guests. */
import { downloadBlob, errorMessage, KeyValues, Loading, notifyError } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useLocation } from 'react-router-dom';
import { longDay, span } from '../common.tsx';
import { inFours, Qr } from './MyBooking.tsx';
import { fileWithKey, useKept, useVisit, type Invite } from './page.ts';
import { Block, Note, PlaceText, Title, Words } from './parts.tsx';

function Stands({ i }: Readonly<{ i: Invite }>) {
  if (i.status === 'cancelled') return <Alert severity="warning">This was cancelled.</Alert>;
  if (i.status === 'pending') return <Alert severity="info">This is not confirmed yet.</Alert>;
  return <Alert severity="success">{i.by} invites you.</Alert>;
}

export function InvitePage() {
  const { api } = useVisit();
  const key = useLocation().hash.slice(1);
  const { data: i, problem, load } = useKept<Invite>(`${api}/invite`, key);
  if (!key) return <Note text="Open the invite with the link in our message to you." />;
  if (problem) return <Alert severity="error" action={<Button color="inherit" onClick={load}>Try again</Button>}>{problem}</Alert>;
  if (!i) return <Loading />;
  const save = () => void fileWithKey(`${api}/invite/calendar`, key).then((blob) => downloadBlob(blob, 'invite.ics'), (error: unknown) => notifyError(errorMessage(error)));
  return (
    <>
      <Title sub={`${longDay(i.startsAt, i.timeZone)}, ${span(i.startsAt, i.endsAt, i.timeZone)} (${i.timeZone})`}>{i.what}</Title>
      <Stands i={i} />
      <Block title="Your invite">
        <KeyValues items={[['Booked by', i.by], ['With', i.with], ['Join online', i.link && <Link key="link" href={i.link} target="_blank" rel="noopener noreferrer">{i.link}</Link>]]} />
        {i.status !== 'cancelled' && <div><Button color="inherit" variant="outlined" onClick={save}>Add to my calendar</Button></div>}
      </Block>
      {i.ticket && (
        <Block title="Your ticket">
          <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>
            {i.ticket.qr && <Qr rows={i.ticket.qr} label="Your ticket" />}
            <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{i.ticket.name}</Typography>
            <Typography variant="body2" sx={{ fontFamily: 'monospace' }}>{inFours(i.ticket.code)}</Typography>
          </Stack>
        </Block>
      )}
      {i.prepare && <Block title="Good to know"><Words>{i.prepare}</Words></Block>}
      {i.place && <Block title="Where"><PlaceText place={{ id: '', phone: '', facilities: [], ...i.place }} full /></Block>}
    </>
  );
}
