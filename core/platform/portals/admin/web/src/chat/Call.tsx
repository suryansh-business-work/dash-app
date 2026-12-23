import { errorMessage, notifyError, notifySuccess, useApi, useOrgStream, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { type Call, type CallEvent, type CallList, callApi, chatApi, nameOf, type Person, post } from './api.ts';

const OVER = ['ended', 'missed', 'declined'];

/**
 * Audio and video calls between the people of a thread, browser to browser. The server rings and passes the signals;
 * whoever is already in a call offers a connection to each person who joins, so two never offer to each other at once.
 */
export function useCalls(me: string, people: Person[]) {
  const { org } = usePortal();
  const list = useApi<CallList>(chatApi(org.slug, '/calls'));
  const [call, setCall] = useState<Call | null>(null);
  const [ringing, setRinging] = useState<Call | null>(null);
  const [remote, setRemote] = useState<Record<string, MediaStream>>({});
  const [muted, setMuted] = useState(false);
  const [dark, setDark] = useState(false);
  const local = useRef<MediaStream | null>(null);
  const peers = useRef(new Map<string, RTCPeerConnection>());
  const current = useRef<Call | null>(null);
  current.current = call;

  const signal = (callId: string, to: string, kind: string, data: unknown) =>
    post(callApi(org.slug, callId, '/signal'), { to, kind, data }).catch((e: unknown) => notifyError(errorMessage(e)));

  const peer = (callId: string, email: string) => {
    const had = peers.current.get(email);
    if (had) return had;
    const pc = new RTCPeerConnection({ iceServers: list.data?.ice });
    local.current?.getTracks().forEach((t) => pc.addTrack(t, local.current!));
    pc.onicecandidate = (e) => { if (e.candidate) void signal(callId, email, 'candidate', e.candidate.toJSON()); };
    pc.ontrack = (e) => setRemote((r) => ({ ...r, [email]: e.streams[0]! }));
    peers.current.set(email, pc);
    return pc;
  };

  const drop = (email: string) => {
    peers.current.get(email)?.close();
    peers.current.delete(email);
    setRemote(({ [email]: _, ...rest }) => rest);
  };

  const cleanup = () => {
    peers.current.forEach((pc) => pc.close());
    peers.current.clear();
    local.current?.getTracks().forEach((t) => t.stop());
    local.current = null;
    setRemote({});
    setMuted(false);
    setDark(false);
    setCall(null);
    list.reload();
  };

  const media = async (video: boolean) => {
    local.current = await navigator.mediaDevices.getUserMedia({ audio: true, video });
  };

  const enter = async (video: boolean, go: () => Promise<Call>) => {
    try {
      await media(video);
      setCall(await go());
    } catch (e) {
      cleanup();
      notifyError(errorMessage(e));
    }
  };

  const start = (thread: string, video: boolean) => enter(video, () => post<Call>(chatApi(org.slug, '/calls'), { thread, video }));

  const answer = async () => {
    const c = ringing!;
    setRinging(null);
    await enter(c.video, () => post<Call>(callApi(org.slug, c.id, '/join')));
  };

  const decline = async () => {
    const c = ringing!;
    setRinging(null);
    await post(callApi(org.slug, c.id, '/decline')).catch((e: unknown) => notifyError(errorMessage(e)));
  };

  const hangUp = async () => {
    const c = current.current!;
    cleanup();
    await post(callApi(org.slug, c.id, '/leave')).catch((e: unknown) => notifyError(errorMessage(e)));
  };

  const toggle = (kind: 'audio' | 'video', off: boolean) => {
    local.current?.getTracks().filter((t) => t.kind === kind).forEach((t) => { t.enabled = !off; });
    (kind === 'audio' ? setMuted : setDark)(off);
  };

  const hear = async (e: CallEvent) => {
    if (e.type === 'signal') {
      const c = current.current;
      if (c?.id !== e.callId) return;
      const pc = peer(c.id, e.from);
      if (e.kind === 'offer') {
        await pc.setRemoteDescription(e.data as RTCSessionDescriptionInit);
        const reply = await pc.createAnswer();
        await pc.setLocalDescription(reply);
        await signal(c.id, e.from, 'answer', reply);
      } else if (e.kind === 'answer') {
        await pc.setRemoteDescription(e.data as RTCSessionDescriptionInit);
      } else {
        await pc.addIceCandidate(e.data as RTCIceCandidateInit);
      }
      return;
    }
    const c = e.call;
    if (current.current?.id !== c.id) {
      if (e.type === 'ring' && c.by !== me && !current.current) setRinging(c);
      else setRinging((r) => (r?.id === c.id && c.status !== 'ringing' ? null : r));
      return;
    }
    if (OVER.includes(c.status)) {
      if (c.status !== 'ended') notifySuccess(c.status === 'declined' ? 'The call was declined.' : 'Nobody answered.');
      cleanup();
      return;
    }
    setCall(c);
    if (e.type === 'joined' && e.email !== me) {
      const pc = peer(c.id, e.email!);
      const offer = await pc.createOffer();
      await pc.setLocalDescription(offer);
      await signal(c.id, e.email!, 'offer', offer);
    }
    if (e.type === 'left') drop(e.email!);
  };

  useOrgStream({ 'admin.call': (d) => { void hear(d as CallEvent).catch((err: unknown) => notifyError(errorMessage(err))); } });

  const dismiss = () => void decline();

  const window = (
    <>
      {ringing && (
        <Dialog open onClose={dismiss} aria-labelledby="ring-title">
          <DialogTitle id="ring-title">{nameOf(people, ringing.by)} is calling</DialogTitle>
          <DialogContent><Typography>{ringing.video ? 'A video call.' : 'An audio call.'}</Typography></DialogContent>
          <DialogActions>
            <Button color="error" onClick={dismiss}>Decline</Button>
            <Button variant="contained" onClick={() => void answer()}>Answer</Button>
          </DialogActions>
        </Dialog>
      )}
      {call && (
        <Dialog open fullWidth maxWidth="md" aria-labelledby="call-title">
          <DialogTitle id="call-title">{call.status === 'ringing' ? 'Ringing…' : `In a call with ${call.joined.filter((p) => p !== me).map((p) => nameOf(people, p)).join(', ')}`}</DialogTitle>
          <DialogContent>
            <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, minmax(0, 1fr))' } }}>
              {Object.entries(remote).map(([email, stream]) => <Screen key={email} label={nameOf(people, email)} stream={stream} />)}
              {call.video && local.current && <Screen label="You" stream={local.current} mine />}
            </Box>
          </DialogContent>
          <DialogActions>
            <Stack direction="row" spacing={1}>
              <Button onClick={() => toggle('audio', !muted)}>{muted ? 'Unmute' : 'Mute'}</Button>
              {call.video && <Button onClick={() => toggle('video', !dark)}>{dark ? 'Camera on' : 'Camera off'}</Button>}
              <Button variant="contained" color="error" onClick={() => void hangUp()}>Hang up</Button>
            </Stack>
          </DialogActions>
        </Dialog>
      )}
    </>
  );
  return { list, call, start, window };
}

/** One person's picture and sound; your own picture plays silent. */
function Screen({ label, stream, mine = false }: Readonly<{ label: string; stream: MediaStream; mine?: boolean }>) {
  return (
    <Stack spacing={0.5}>
      <video
        aria-label={label}
        autoPlay
        playsInline
        muted={mine}
        style={{ width: '100%', borderRadius: 8, background: '#000' }}
        ref={(el) => { if (el && el.srcObject !== stream) el.srcObject = stream; }}
      />
      <Typography variant="caption">{label}</Typography>
    </Stack>
  );
}
