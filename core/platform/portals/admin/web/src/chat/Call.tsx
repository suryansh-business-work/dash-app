import { errorMessage, notifyError, notifySuccess, msg, StatusChip, t, type Tone, useApi, useOrgStream, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';
import { type Call, type CallEvent, type CallList, callApi, chatApi, nameOf, type Person, post } from './api.ts';
import { RecordingBar, useCallRecorder } from './CallRecorder.tsx';
import { DeviceDialog } from './DeviceDialog.tsx';
import { type Choice, type Counts, openMedia, playThrough, type Quality, qualityOf, readChoice } from './devices.ts';
import { chime } from './sounds.ts';

/** How often the connections are looked at. */
export const LOOK_MS = 3000;
const RING_MS = 2500;
const OVER = ['ended', 'missed', 'declined'];

/**
 * Audio and video calls between the people of a thread, browser to browser. The server rings and passes the signals;
 * whoever is already in a call offers a connection to each person who joins, so two never offer to each other at once.
 */
export function useCalls(me: string, people: Person[], sounds = false) {
  const { org } = usePortal();
  const list = useApi<CallList>(chatApi(org.slug, '/calls'));
  const [call, setCall] = useState<Call | null>(null);
  const [ringing, setRinging] = useState<Call | null>(null);
  const [remote, setRemote] = useState<Record<string, MediaStream>>({});
  const [muted, setMuted] = useState(false);
  const [dark, setDark] = useState(false);
  const [screen, setScreen] = useState<MediaStream | null>(null);
  const shown = useRef<MediaStream | null>(null);
  const local = useRef<MediaStream | null>(null);
  const peers = useRef(new Map<string, RTCPeerConnection>());
  const current = useRef<Call | null>(null);
  const [speaker, setSpeaker] = useState(() => readChoice().speaker);
  const [choosing, setChoosing] = useState(false);
  const [quality, setQuality] = useState<Record<string, Quality | null>>({});
  const counts = useRef(new Map<string, Counts>());
  const [switched, setSwitched] = useState(0);
  current.current = call;

  const signal = (callId: string, to: string, kind: string, data: unknown) =>
    post(callApi(org.slug, callId, '/signal'), { to, kind, data }).catch((e: unknown) => notifyError(errorMessage(e)));

  /** The other side sees the shared screen, else the camera, else nothing: all on the one line for a picture. */
  const showOn = (pc: RTCPeerConnection) => {
    const line = pc.getTransceivers().find((x) => x.receiver.track.kind === 'video')!;
    const picture = [shown.current, local.current].flatMap((s) => s?.getTracks() ?? []).find((x) => x.kind === 'video');
    return line.sender.replaceTrack(picture ?? null);
  };

  const share = (stream: MediaStream | null) => {
    shown.current?.getTracks().forEach((x) => x.stop());
    shown.current = stream;
    setScreen(stream);
  };

  const sayScreen = (on: boolean) => post<Call>(callApi(org.slug, current.current!.id, '/screen'), { on });

  const stopScreen = async () => {
    share(null);
    await Promise.all([...peers.current.values()].map(showOn));
    await sayScreen(false).catch((e: unknown) => notifyError(errorMessage(e)));
  };

  const showScreen = async () => {
    let stream: MediaStream | null = null;
    try {
      stream = await navigator.mediaDevices.getDisplayMedia({ video: true });
      await sayScreen(true);
      share(stream);
      // The browser has a button of its own to stop.
      stream.getTracks().forEach((x) => { x.onended = () => void stopScreen(); });
      await Promise.all([...peers.current.values()].map(showOn));
    } catch (e) {
      stream?.getTracks().forEach((x) => x.stop());
      // Closing the browser's own window without choosing is no failure.
      if (!(e instanceof DOMException && e.name === 'NotAllowedError')) notifyError(errorMessage(e));
    }
  };

  const peer = (callId: string, email: string, offers = false) => {
    const had = peers.current.get(email);
    if (had) return had;
    const pc = new RTCPeerConnection({ iceServers: list.data?.ice });
    local.current!.getTracks().forEach((track) => pc.addTrack(track, local.current!));
    // Whoever offers makes room for a picture, so that a screen can be shown later in an audio call too.
    if (offers && !local.current!.getTracks().some((track) => track.kind === 'video')) pc.addTransceiver('video', { direction: 'sendrecv', streams: [local.current!] });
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
    local.current?.getTracks().forEach((track) => track.stop());
    local.current = null;
    share(null);
    setRemote({});
    setMuted(false);
    setDark(false);
    setCall(null);
    list.reload();
  };

  const media = async (video: boolean) => {
    local.current = await openMedia({ audio: true, video });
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

  /** Another microphone, camera or speaker during a call: the others go on hearing and seeing without a break. */
  const switchTo = async (chosen: keyof Choice) => {
    setSpeaker(readChoice().speaker);
    const mine = local.current;
    const kind = chosen === 'microphone' ? 'audio' : 'video';
    const old = mine?.getTracks().find((x) => x.kind === kind);
    if (chosen === 'speaker' || !mine || !old) return;
    try {
      const next = (await openMedia({ audio: kind === 'audio', video: kind === 'video' })).getTracks()[0]!;
      next.enabled = old.enabled;
      mine.removeTrack(old);
      mine.addTrack(next);
      old.stop();
      setSwitched((n) => n + 1);
      // While a screen is shown its line has the screen, not the camera.
      await Promise.all([...peers.current.values()].flatMap((pc) => pc.getTransceivers()).filter((x) => x.sender.track === old).map((x) => x.sender.replaceTrack(next)));
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };

  const toggle = (kind: 'audio' | 'video', off: boolean) => {
    local.current?.getTracks().filter((track) => track.kind === kind).forEach((track) => { track.enabled = !off; });
    (kind === 'audio' ? setMuted : setDark)(off);
  };

  const hear = async (e: CallEvent) => {
    if (e.type === 'recorded') {
      list.reload();
      return;
    }
    if (e.type === 'signal') {
      const c = current.current;
      if (c?.id !== e.callId) return;
      const pc = peer(c.id, e.from);
      if (e.kind === 'offer') {
        await pc.setRemoteDescription(e.data as RTCSessionDescriptionInit);
        const line = pc.getTransceivers().find((x) => x.receiver.track.kind === 'video')!;
        line.direction = 'sendrecv';
        line.sender.setStreams(local.current!);
        await showOn(pc);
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
      const pc = peer(c.id, e.email!, true);
      await showOn(pc);
      const offer = await pc.createOffer();
      await pc.setLocalDescription(offer);
      await signal(c.id, e.email!, 'offer', offer);
    }
    if (e.type === 'left') drop(e.email!);
  };

  useOrgStream({ 'admin.call': (d) => { void hear(d as CallEvent).catch((err: unknown) => notifyError(errorMessage(err))); } });

  useCallRecorder({ call, me, mine: () => local.current, remote, switched, onKept: list.reload });

  const rings = Boolean(ringing) && sounds;
  useEffect(() => {
    if (!rings) return undefined;
    chime('ring');
    const timer = setInterval(() => chime('ring'), RING_MS);
    return () => clearInterval(timer);
  }, [rings]);

  const callId = call?.id;
  useEffect(() => {
    if (!callId) return undefined;
    const look = async () => {
      for (const [email, pc] of peers.current) {
        const now = qualityOf((await pc.getStats() as unknown as Map<string, Record<string, unknown>>).values(), counts.current.get(email) ?? { lost: 0, got: 0 });
        counts.current.set(email, now.counts);
        setQuality((all) => ({ ...all, [email]: now.quality }));
      }
    };
    const timer = setInterval(() => void look(), LOOK_MS);
    return () => { clearInterval(timer); counts.current.clear(); setQuality({}); };
  }, [callId]);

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
            {call.sharing && <Typography variant="body2" aria-live="polite" sx={{ mb: 1 }}>{call.sharing === me ? t('You show your screen.') : t('{{who}} shows their screen.', { who: nameOf(people, call.sharing) })}</Typography>}
            {call.status === 'live' && <Stack spacing={1} sx={{ mb: 1 }}><RecordingBar call={call} me={me} people={people} /></Stack>}
            <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, minmax(0, 1fr))' } }}>
              {Object.entries(remote).map(([email, stream]) => <Screen key={email} label={nameOf(people, email)} stream={stream} wide={call.sharing === email} speaker={speaker} quality={quality[email]} />)}
              {screen && <Screen label={t('Your screen')} stream={screen} mine wide />}
              {call.video && local.current && <Screen label="You" stream={local.current} mine />}
            </Box>
          </DialogContent>
          <DialogActions>
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', justifyContent: 'flex-end' }}>
              <Button onClick={() => toggle('audio', !muted)}>{muted ? 'Unmute' : 'Mute'}</Button>
              {call.video && <Button onClick={() => toggle('video', !dark)}>{dark ? 'Camera on' : 'Camera off'}</Button>}
              <Button onClick={() => setChoosing(true)}>{t('Devices')}</Button>
              {'getDisplayMedia' in navigator.mediaDevices && (screen
                ? <Button onClick={() => void stopScreen()}>{t('Stop sharing')}</Button>
                : <Button disabled={Boolean(call.sharing)} onClick={() => void showScreen()}>{t('Share screen')}</Button>)}
              <Button variant="contained" color="error" onClick={() => void hangUp()}>Hang up</Button>
            </Stack>
          </DialogActions>
        </Dialog>
      )}
      {choosing && <DeviceDialog onClose={() => setChoosing(false)} onChanged={(kind) => void switchTo(kind)} />}
    </>
  );
  return { list, call, start, window, chooseDevices: () => setChoosing(true) };
}

const SAID: Record<Quality, [string, Tone]> = { good: [msg('Good connection'), 'good'], fair: [msg('Fair connection'), 'warn'], poor: [msg('Poor connection'), 'bad'] };

/** One person's picture and sound, large when it is a shared screen; your own picture plays silent. */
function Screen({ label, stream, mine = false, wide = false, speaker = '', quality }: Readonly<{
  label: string; stream: MediaStream; mine?: boolean; wide?: boolean; speaker?: string; quality?: Quality | null;
}>) {
  const video = useRef<HTMLVideoElement>(null);
  useEffect(() => { video.current!.srcObject = stream; }, [stream]);
  useEffect(() => { if (speaker) void playThrough(video.current!, speaker).catch((e: unknown) => notifyError(errorMessage(e))); }, [speaker]);
  return (
    <Stack spacing={0.5} sx={{ gridColumn: wide ? '1 / -1' : undefined, order: wide ? -1 : 0 }}>
      <video aria-label={label} autoPlay playsInline muted={mine} style={{ width: '100%', borderRadius: 8, background: '#000' }} ref={video} />
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}>
        <Typography variant="caption">{label}</Typography>
        {quality && <StatusChip label={t(SAID[quality][0])} tone={SAID[quality][1]} />}
      </Stack>
    </Stack>
  );
}
