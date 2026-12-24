/** At the door: a ticket is typed, or read by the camera where the browser can, and the screen says who may go in. */
import { ApiError, Card, errorMessage, Form, FormSubmit, FormText, useApi, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import type { LetIn, Today } from './api.ts';
import { clock, Line, Lines, money, Page, send, useDesk, when } from './common.tsx';

type Said = { at: number; code: string; ok: LetIn | null; no: string; used: string };
type Detector = { detect: (from: HTMLVideoElement) => Promise<Array<{ rawValue: string }>> };
type DetectorClass = new (options: { formats: string[] }) => Detector;

/** Chrome and Android read codes by themselves; elsewhere the code is typed or comes from a hand scanner. */
export const detector = (): DetectorClass | undefined => (window as unknown as { BarcodeDetector?: DetectorClass }).BarcodeDetector;

function Camera({ Reader, onCode }: Readonly<{ Reader: DetectorClass; onCode: (code: string) => void }>) {
  const video = useRef<HTMLVideoElement>(null);
  const tell = useRef(onCode);
  tell.current = onCode;
  const [problem, setProblem] = useState('');
  useEffect(() => {
    const reader = new Reader({ formats: ['qr_code'] });
    let stream: MediaStream | null = null;
    let timer = 0;
    let last = '';
    let closed = false;
    const look = async () => {
      // A frame that cannot be read is followed by the next one.
      const found = await reader.detect(video.current!).catch(() => []);
      const code = found[0]?.rawValue ?? '';
      if (code && code !== last) tell.current(code);
      // The same ticket held up for long counts once.
      if (code) last = code;
      if (!closed) timer = window.setTimeout(() => void look(), 250);
    };
    navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' } }).then(
      async (opened) => {
        stream = opened;
        if (closed) return opened.getTracks().forEach((t) => t.stop());
        video.current!.srcObject = opened;
        await video.current!.play();
        return look();
      },
      () => setProblem('The camera could not be opened. Allow it in the browser, or type the code.'),
    );
    return () => {
      closed = true;
      window.clearTimeout(timer);
      stream?.getTracks().forEach((t) => t.stop());
    };
  }, [Reader]);
  if (problem) return <Alert severity="warning">{problem}</Alert>;
  return <video ref={video} muted playsInline aria-label="What the camera sees" style={{ width: '100%', maxWidth: 420, borderRadius: 4, background: '#000' }} />;
}

const spoken = ({ ok, no, used }: Said) => (ok
  ? <><strong>{ok.name} can go in.</strong> {ok.what}{ok.ticketType && ` (${ok.ticketType})`}, {when(ok.startsAt, ok.timeZone)}. {ok.came} of {ok.of} are here.{ok.unpaid > 0 && ` Still to pay: ${money(ok.unpaid)}.`}</>
  : <><strong>Do not let in.</strong> {no}{used && ` It was used at ${used}.`}</>);

export function CheckIn({ title }: Readonly<{ title: string }>) {
  const { api } = useDesk('check-in');
  const [query, setQuery] = useSearchParams();
  const event = query.get('event') ?? '';
  const today = useApi<Today>(api('today'));
  const [camera, setCamera] = useState(false);
  const [said, setSaid] = useState<Said[]>([]);
  const Reader = detector();
  const check = async (code: string) => {
    let next: Said = { at: Date.now(), code, ok: null, no: '', used: '' };
    try {
      next = { ...next, ok: await send<LetIn>('POST', api('check-in'), { code, event }) };
    } catch (error) {
      const at = error instanceof ApiError ? (error.body as { cameAt?: string } | null)?.cameAt : undefined;
      next = { ...next, no: errorMessage(error), used: at ? clock(at, today.data?.timeZone ?? 'UTC') : '' };
    }
    setSaid((all) => [next, ...all].slice(0, 20));
  };
  const form = useSchemaForm(y.object({ code: y.string().trim().required('Enter the code on the ticket.') }), {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => { await check(code); form.reset(); form.setFocus('code'); },
  });
  const events = today.data?.events ?? [];
  const last = said[0];
  return (
    <Page title={title} description="Read or type the code on a ticket. Each person has their own.">
      <Card>
        <Stack spacing={2}>
          <TextField select label="At this door" value={event} onChange={(e) => setQuery(e.target.value ? { event: e.target.value } : {})} slotProps={{ inputLabel: { shrink: true }, select: { displayEmpty: true } }} sx={{ maxWidth: 420 }}>
            <MenuItem value="">Every booking</MenuItem>
            {events.map((e) => <MenuItem key={e.id} value={e.id}>{clock(e.startsAt, e.timeZone)} {e.title}</MenuItem>)}
            {event && !events.some((e) => e.id === event) && <MenuItem value={event}>The event you came from</MenuItem>}
          </TextField>
          <Form form={form} label="Check a ticket">
            <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start', flexWrap: 'wrap' }}>
              <FormText name="code" label="Code on the ticket" autoComplete="off" autoFocus sx={{ flex: '1 1 220px', maxWidth: 420 }} />
              <FormSubmit busyLabel="Checking…">Check</FormSubmit>
              {Reader && <Button color="inherit" variant="outlined" onClick={() => setCamera(!camera)}>{camera ? 'Close the camera' : 'Use the camera'}</Button>}
            </Stack>
          </Form>
          {!Reader && <Typography variant="body2" color="text.secondary">This browser cannot read codes with the camera. Chrome and Edge on a phone can; a hand scanner works everywhere.</Typography>}
          {camera && Reader && <Camera Reader={Reader} onCode={(code) => void check(code)} />}
          <div role="status">{last && <Alert severity={last.ok ? 'success' : 'error'} sx={{ fontSize: '1rem' }}>{spoken(last)}</Alert>}</div>
        </Stack>
      </Card>
      {said.length > 1 && (
        <Lines title="Before that" empty="">
          {said.slice(1).map((s) => <Line key={s.at} main={s.ok ? s.ok.name : s.code} detail={s.ok ? ['Went in', s.ok.what, s.ok.ticketType].filter(Boolean).join(', ') : s.no} />)}
        </Lines>
      )}
    </Page>
  );
}
