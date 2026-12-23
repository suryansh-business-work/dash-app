/**
 * The call window: one for the whole CRM (it stays open while moving between pages, and a live call or a call being
 * set up comes back after a reload). Setup picks the connection, the number to call and your phone; the live view shows the status
 * (pushed over the org stream, polled as a fallback), the clock, End call and Call again. Closing during a live call
 * asks first. While the call is live its transcript lines show as they come, with a search box. A call ringing the
 * organization's number opens the incoming-call window wherever you are.
 */
import {
  errorMessage, FloatingWindow, Form, FormAutocomplete, FormSelect, FormSubmit, FormText, Loading, notifyError, Problem, StatusChip, useApi, useConfirm, useOrgStream, usePolling,
  usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import CallOutlined from '@mui/icons-material/CallOutlined';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { callSchema } from '../../schemas.ts';
import { activeCall, CALL_STATUS_LABEL, callsPath, callStatus, clock, controlCall, startCall, type CallSetup, type CommLog, type Segment } from './api.ts';
import { STATUS_TONE } from './CommsTab.tsx';
import { IncomingCalls } from './PhoneCalls.tsx';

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
  const form = useSchemaForm(callSchema, {
    defaultValues: { provider: (s.providers.find((p) => p.provider === s.provider) ?? s.providers[0])?.provider ?? '', to: target.to, agentPhone: s.agentNumber ?? '' },
    onSubmit: async ({ to, agentPhone }) => onStarted((await startCall(org.slug, { lead: target.leadId, to, contactName: target.contactName, agentPhone })).log),
  });
  const chosen = s.providers.find((p) => p.provider === form.watch('provider'));
  return (
    <Form form={form} spacing={1.5} sx={{ p: 1.5 }}>
      {!s.configured && <Alert severity="warning">Calls are not set up for this organization. Add a call connection in Integrations.</Alert>}
      <FormSelect name="provider" label="Call through" options={s.providers.map((p) => ({ value: p.provider, label: p.label }))} />
      <TextField size="small" label="Call from" value={chosen?.fromNumber ?? 'No Number Configured'} slotProps={{ input: { readOnly: true } }} helperText="The number the contact sees is set on the call connection." />
      <FormAutocomplete name="to" label="Call to" freeSolo options={target.numbers.map((n) => ({ value: n, label: n }))} />
      <FormText name="agentPhone" label="Your phone" hint="It rings first; the contact is called when you answer." />
      <Stack direction="row" spacing={1}>
        <StatusChip label={chosen?.recordingEnabled ? 'Recording on' : 'Recording off'} />
        <StatusChip label={chosen?.liveTranscription ? 'Live transcript on' : 'Live transcript off'} />
      </Stack>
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

function Live({ log, streamDown, onEnd, onAgain }: Readonly<{ log: CommLog; streamDown: boolean; onEnd: () => Promise<void>; onAgain: () => void }>) {
  const [ending, setEnding] = useState(false);
  const now = useNow(log.live);
  const started = new Date(log.createdAt).getTime();
  const end = log.updatedAt ? new Date(log.updatedAt).getTime() : now;
  const talked = log.live ? null : log.talkSeconds ?? null;
  const seconds = talked ?? Math.round(((log.live ? now : end) - started) / 1000);
  return (
    <Stack spacing={1.5} sx={{ p: 1.5 }}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <StatusChip label={CALL_STATUS_LABEL[log.status] ?? log.status} tone={STATUS_TONE[log.status] ?? 'neutral'} />
        <Typography variant="body2" color="text.secondary">{log.contactName ? `${log.contactName} · ` : ''}{log.contactValue}</Typography>
      </Stack>
      <Box>
        <Typography variant="h4" component="p" aria-label="Duration">{clock(seconds)}</Typography>
        <Typography variant="caption" color="text.secondary">{talked === null ? 'Since the call was started' : 'Talk time'}</Typography>
      </Box>
      {streamDown && log.live && <Alert severity="info">Live updates are reconnecting. The call status is still being checked.</Alert>}
      {log.live && <Typography variant="caption" color="text.secondary">Mute and hold are not available on calls placed through Integrations.</Typography>}
      {(log.live || (log.transcriptSegments ?? []).length > 0) && <LiveTranscript lines={log.transcriptSegments ?? []} />}
      {log.status === 'FAILED' && log.errorMessage && <Alert severity="error">{log.errorMessage}</Alert>}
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
      setLog(await controlCall(org.slug, log!.id, 'END'));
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
