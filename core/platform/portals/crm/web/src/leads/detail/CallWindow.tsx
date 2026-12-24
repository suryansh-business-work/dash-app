/**
 * The call window: one for the whole CRM (it stays open while moving between pages, and a live call or a call being
 * set up comes back after a reload). Setup picks where you talk (your phone or this browser), the connection and the
 * number to call; the live view shows who rings and the status (pushed over the org stream, polled as a fallback), the
 * clock, End call and Call again, and for a call from this browser mute, hold and the keypad. Closing during a live call
 * asks first. While the call is live its transcript lines show as they come, with a search box. A call ringing the
 * organization's number opens the incoming-call window wherever you are.
 */
import {
  errorMessage, FloatingWindow, Form, FormAutocomplete, FormSelect, FormSubmit, FormText, Loading, notifyError, Problem, StatusChip, useApi, useConfirm, useOrgStream, usePolling,
  usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import CallOutlined from '@mui/icons-material/CallOutlined';
import DialpadOutlined from '@mui/icons-material/DialpadOutlined';
import MicOffOutlined from '@mui/icons-material/MicOffOutlined';
import MicOutlined from '@mui/icons-material/MicOutlined';
import PauseOutlined from '@mui/icons-material/PauseOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { callSchema } from '../../schemas.ts';
import {
  activeCall, CALL_PHASE_LABEL, CALL_STATUS_LABEL, callsPath, callStatus, clock, controlCall, startCall, type CallConnection, type CallSetup, type CommLog, type Segment,
} from './api.ts';
import { browserEvent } from './callingApi.ts';
import { STATUS_TONE } from './CommsTab.tsx';
import { IncomingCalls } from './PhoneCalls.tsx';
import { dial, hangUp, pressKey, settled, signIn, toggleHold, toggleMute, usePhone, type PhoneCallState } from './webphone.ts';

export type CallTarget = { leadId: string; leadName: string; to: string; contactName?: string; numbers: string[] };

type CallApi = { open: (target: CallTarget) => void; current: CallTarget | null };
const CallContext = createContext<CallApi | null>(null);

/** Opens the call window (a no-op outside a `CallProvider`). */
export function useCall(): CallApi {
  return useContext(CallContext) ?? { open: () => undefined, current: null };
}

function useNow(enabled: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!enabled) return undefined;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [enabled]);
  return now;
}

function Setup({ target, onStarted }: Readonly<{ target: CallTarget; onStarted: (log: CommLog) => void }>) {
  const { org } = usePortal();
  const setup = useApi<CallSetup>(`${callsPath(org.slug)}/setup`);
  if (setup.loading && !setup.data) return <Loading />;
  if (setup.error && !setup.data) return <Problem error={setup.error} retry={setup.reload} />;
  return <SetupForm s={setup.data!} target={target} onStarted={onStarted} />;
}

function SetupForm({ s, target, onStarted }: Readonly<{ s: CallSetup; target: CallTarget; onStarted: (log: CommLog) => void }>) {
  const { org } = usePortal();
  // Asked aside: Integrations may take a moment, and the default connection works without its answer.
  const through = useApi<{ connections: CallConnection[] }>(`${callsPath(org.slug)}/connections`);
  const connections = through.data?.connections ?? [];
  const form = useSchemaForm(callSchema, {
    defaultValues: { talkFrom: 'PHONE', connection: '', to: target.to, agentPhone: s.agentNumber ?? '' },
    onSubmit: async ({ talkFrom, connection, to, agentPhone }) => {
      const call = { lead: target.leadId, to, contactName: target.contactName };
      if (talkFrom === 'PHONE') {
        onStarted((await startCall(org.slug, { ...call, agentPhone, connection })).log);
        return;
      }
      // Signed in first: a call that this browser cannot place is not logged on the lead.
      await signIn(org.slug);
      const { log, dial: number } = await startCall(org.slug, { ...call, agentPhone: '', talkFrom });
      onStarted(log);
      dial(org.slug, log.id, number!);
    },
  });
  const browser = form.watch('talkFrom') === 'BROWSER';
  const picked = form.watch('connection');
  const chosen = connections.find((c) => (picked ? c.id === picked : c.isDefault));
  return (
    <Form form={form} spacing={1.5} sx={{ p: 1.5 }}>
      {!s.configured && <Alert severity="warning">Calls are not set up for this organization. Add a call connection in Integrations.</Alert>}
      <FormSelect name="talkFrom" label="Talk from" options={[{ value: 'PHONE', label: 'My phone' }, { value: 'BROWSER', label: 'This browser' }]} />
      {!browser && (
        <>
          <FormSelect name="connection" label="Call through" options={[{ value: '', label: 'Default call connection' }, ...connections.map((c) => ({ value: c.id, label: `${c.name} (${c.provider})` }))]} />
          <TextField size="small" label="Call from" value={chosen?.from || 'The number of the call connection'} slotProps={{ input: { readOnly: true } }} helperText="The number the contact sees is set on the call connection." />
        </>
      )}
      <FormAutocomplete name="to" label="Call to" freeSolo options={target.numbers.map((n) => ({ value: n, label: n }))} />
      {browser
        ? <Typography variant="caption" color="text.secondary">You talk through this computer’s microphone and speakers. Keep this tab open during the call.</Typography>
        : <FormText name="agentPhone" label="Your phone" hint="It rings first; the contact is called when you answer." />}
      {!browser && chosen && <Box><StatusChip label={chosen.recording ? 'Recording on' : 'Recording off'} /></Box>}
      <Typography variant="caption" color="text.secondary">{s.note}</Typography>
      <FormSubmit color="primary" startIcon={<CallOutlined />} disabled={!s.configured} busyLabel="Starting…">Start Call</FormSubmit>
    </Form>
  );
}

/** The lines that contain the search, case ignored; every line when the search is blank. */
export function matchLines(lines: readonly Segment[], q: string): Segment[] {
  const needle = q.trim().toLowerCase();
  return needle ? lines.filter((l) => l.text.toLowerCase().includes(needle)) : [...lines];
}

function LiveTranscript({ lines }: Readonly<{ lines: readonly Segment[] }>) {
  const [q, setQ] = useState('');
  const shown = matchLines(lines, q);
  return (
    <Stack spacing={1}>
      <TextField size="small" label="Search the transcript" value={q} onChange={(e) => setQ(e.target.value)} />
      <Stack spacing={0.5} sx={{ maxHeight: 180, overflowY: 'auto' }} aria-label="Live transcript" role="log">
        {lines.length === 0 && <Typography variant="body2" color="text.secondary">The transcript shows here as the call goes on.</Typography>}
        {lines.length > 0 && shown.length === 0 && <Typography variant="body2" color="text.secondary">No line matches “{q.trim()}”.</Typography>}
        {shown.map((l) => (
          <Typography key={l.seq} variant="body2"><b>{l.speaker === 'AGENT' ? 'You' : 'Lead'}:</b> {l.text}</Typography>
        ))}
      </Stack>
    </Stack>
  );
}

const KEYS = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];

/** What a call from this browser can do while it goes on. */
function PhoneControls({ call }: Readonly<{ call: PhoneCallState }>) {
  const [keypad, setKeypad] = useState(false);
  return (
    <Stack spacing={1}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button variant={call.muted ? 'contained' : 'outlined'} aria-pressed={call.muted} startIcon={call.muted ? <MicOffOutlined /> : <MicOutlined />} disabled={!call.talking || call.held} onClick={toggleMute}>Mute</Button>
        <Button variant={call.held ? 'contained' : 'outlined'} aria-pressed={call.held} startIcon={<PauseOutlined />} disabled={!call.talking || call.holding} onClick={toggleHold}>Hold</Button>
        <Button variant={keypad ? 'contained' : 'outlined'} aria-expanded={keypad} startIcon={<DialpadOutlined />} disabled={!call.talking} onClick={() => setKeypad(!keypad)}>Keypad</Button>
      </Stack>
      {keypad && call.talking && (
        <Box role="group" aria-label="Keypad" sx={{ display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: 0.5 }}>
          {KEYS.map((k) => <Button key={k} variant="outlined" onClick={() => pressKey(k)}>{k}</Button>)}
        </Box>
      )}
    </Stack>
  );
}

/** The clock of a call: the talk once both talk, else the time since it was started. */
function lasted(log: CommLog, now: number): { seconds: number; label: string } {
  if (!log.live && log.talkSeconds != null) return { seconds: log.talkSeconds, label: 'Talk time' };
  const until = log.live || !log.updatedAt ? now : new Date(log.updatedAt).getTime();
  const talking = log.live && log.answeredAt;
  const from = new Date(talking || log.createdAt).getTime();
  return { seconds: Math.max(0, Math.round((until - from) / 1000)), label: talking ? 'Talk time' : 'Since the call was started' };
}

function Live({ log, streamDown, onEnd, onAgain }: Readonly<{ log: CommLog; streamDown: boolean; onEnd: () => Promise<void>; onAgain: () => void }>) {
  const [ending, setEnding] = useState(false);
  const phone = usePhone();
  const here = phone.call?.log === log.id ? phone.call : null;
  const { seconds, label } = lasted(log, useNow(log.live));
  const said = (log.live && CALL_PHASE_LABEL[log.phase ?? '']) || (CALL_STATUS_LABEL[log.status] ?? log.status);
  return (
    <Stack spacing={1.5} sx={{ p: 1.5 }}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <StatusChip label={said} tone={STATUS_TONE[log.status] ?? 'neutral'} />
        <Typography variant="body2" color="text.secondary">{log.contactName ? `${log.contactName} · ` : ''}{log.contactValue}</Typography>
      </Stack>
      <Box>
        <Typography variant="h4" component="p" aria-label="Duration">{clock(seconds)}</Typography>
        <Typography variant="caption" color="text.secondary">{label}</Typography>
      </Box>
      {streamDown && log.live && <Alert severity="info">Live updates are reconnecting. The call status is still being checked.</Alert>}
      {here && <PhoneControls call={here} />}
      {log.live && !here && (
        <Typography variant="caption" color="text.secondary">
          {log.mode === 'BROWSER' ? 'This call is not in this tab: it goes on in another one, or ended when the page was reloaded. End it here to close it.' : 'Mute and hold are on your phone.'}
        </Typography>
      )}
      {(log.live || (log.transcriptSegments ?? []).length > 0) && <LiveTranscript lines={log.transcriptSegments ?? []} />}
      {log.status === 'FAILED' && log.errorMessage && <Alert severity="error">{log.errorMessage}</Alert>}
      {log.warning && <Alert severity="warning">{`The line may still be open: hang up on your phone. ${log.warning}`}</Alert>}
      {log.live ? (
        <Button color="error" variant="contained" disabled={ending} onClick={() => { setEnding(true); void onEnd().finally(() => setEnding(false)); }}>{ending ? 'Ending…' : 'End call'}</Button>
      ) : (
        <Button variant="outlined" onClick={onAgain}>Call again</Button>
      )}
      <Typography variant="caption" color="text.secondary">The recording, transcript and AI summary are saved to this lead&apos;s Communication Log.</Typography>
    </Stack>
  );
}

const STORE = 'crm.callTarget';

export function CallProvider({ children }: Readonly<{ children: ReactNode }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [target, setTarget] = useState<CallTarget | null>(null);
  const [log, setLog] = useState<CommLog | null>(null);
  const [streamDown, setStreamDown] = useState(false);

  // A live call, or a call being set up, comes back after a reload or on another page.
  useEffect(() => {
    let gone = false;
    let saved: CallTarget | null = null;
    try { saved = JSON.parse(sessionStorage.getItem(STORE) ?? 'null') as CallTarget | null; } catch { saved = null; }
    if (saved) setTarget(saved);
    activeCall(org.slug).then((r) => {
      if (gone || !r.call) return;
      setTarget(saved && saved.leadId === r.call.lead ? saved : { leadId: r.call.lead, leadName: r.call.contactName || r.call.contactValue, to: r.call.contactValue, numbers: [r.call.contactValue] });
      setLog(r.call);
    }).catch(() => undefined);
    return () => { gone = true; };
  }, [org.slug]);

  const refresh = useCallback(() => {
    callStatus(org.slug, log!.id).then(setLog).catch(() => undefined);
  }, [org.slug, log]);

  // The browser knows first that its call is over; the server is asked once it was told.
  const phone = usePhone();
  const over = Boolean(log?.live && log.mode === 'BROWSER' && !phone.call);
  // Once, when it ends: `refresh` is another one after each answer.
  useEffect(() => { if (over) void settled().then(refresh); }, [over]);

  const status = useOrgStream({
    'crm.call': (d) => { if ((d as { log?: string } | null)?.log === log?.id) refresh(); },
    'crm.comms': (d) => { if ((d as { log?: string } | null)?.log === log?.id) refresh(); },
  }, { enabled: Boolean(log?.live), onResync: refresh });
  useEffect(() => setStreamDown(status === 'closed'), [status]);
  usePolling(refresh, { intervalMs: 4000, enabled: Boolean(log?.live) });

  const open = useCallback((t: CallTarget) => {
    if (log?.live) {
      notifyError('Finish your current call before starting another.');
      return;
    }
    sessionStorage.setItem(STORE, JSON.stringify(t));
    setTarget(t);
    setLog(null);
  }, [log]);

  const end = async () => {
    try {
      const { id, mode } = log!;
      if (mode !== 'BROWSER') setLog(await controlCall(org.slug, id, 'END'));
      else if (hangUp(id)) await settled();
      else setLog(await browserEvent(org.slug, id, 'COMPLETED'));
    } catch (e) {
      notifyError(errorMessage(e));
      refresh();
    }
  };

  const close = async () => {
    if (log?.live) {
      const endIt = await confirm({
        title: 'The call is still active',
        message: 'Closing this window can interrupt your call. End the call first, or keep it going.',
        confirmLabel: 'End call and close',
        cancelLabel: 'Continue call',
        destructive: true,
      });
      if (!endIt) return;
      await end();
    }
    sessionStorage.removeItem(STORE);
    setTarget(null);
    setLog(null);
  };

  const api = useMemo(() => ({ open, current: target }), [open, target]);
  return (
    <CallContext.Provider value={api}>
      {children}
      <IncomingCalls />
      {target && (
        <FloatingWindow title={`Call · ${target.leadName}`} icon={<CallOutlined fontSize="small" />} onClose={() => void close()} width={400} height={560}>
          {log
            ? <Live log={log} streamDown={streamDown} onEnd={end} onAgain={() => setLog(null)} />
            : <Setup target={target} onStarted={setLog} />}
        </FloatingWindow>
      )}
    </CallContext.Provider>
  );
}
