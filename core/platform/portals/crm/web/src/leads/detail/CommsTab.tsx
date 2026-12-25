/**
 * The Communications tab: every email and call sent from the CRM to this lead and the emails they sent, newest first. Chips All / Email / Call
 * with counts, a search (300 ms), live refresh on call and comms events; each call shows its numbers, cost,
 * transcript (by speaker) and the AI summary (key points, sentiment, outcome, follow-ups).
 */
import {
  Card, EmailStatusBadge, Empty, errorMessage, formatDateTime, FormDialog, FormText, Loading, notifyError, notifySuccess, Problem, StatusChip, type Tone, useDebounced,
  useOrgStream, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import CallOutlined from '@mui/icons-material/CallOutlined';
import EmailOutlined from '@mui/icons-material/EmailOutlined';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { recordingSchema, transcriptSchema } from '../../schemas.ts';
import { clock, commsQuery, listComms, requestTranscript, saveTranscript, setRecording, summarize, type CallStep, type CommLog, type CommPage } from './api.ts';
import { ConversationDialog } from './ConversationDialog.tsx';

export const STATUS_TONE: Record<string, Tone> = {
  QUEUED: 'neutral', SENT: 'info', DELIVERED: 'good', INITIATED: 'info', RINGING: 'info', IN_PROGRESS: 'info', COMPLETED: 'good',
  NO_ANSWER: 'warn', BUSY: 'warn', FAILED: 'bad', RECEIVED: 'good',
};
const STATUS_LABEL: Record<string, string> = {
  QUEUED: 'Queued', SENT: 'Sent', DELIVERED: 'Delivered', INITIATED: 'Initiated', RINGING: 'Ringing', IN_PROGRESS: 'In progress', COMPLETED: 'Completed',
  NO_ANSWER: 'No answer', BUSY: 'Busy', FAILED: 'Failed', RECEIVED: 'Received',
};
const SENTIMENT_TONE: Record<string, Tone> = { POSITIVE: 'good', NEUTRAL: 'neutral', NEGATIVE: 'bad', MIXED: 'warn' };

/** The cost line of a call: amount and currency, or "Cost not reported yet". */
export function costText(log: Pick<CommLog, 'costAmount' | 'costCurrency'>): string {
  if (log.costAmount === null || log.costAmount === undefined) return 'Cost not reported yet';
  return `${log.costAmount} ${log.costCurrency ?? ''}`.trim();
}

function PasteTranscript({ onClose, onSave }: Readonly<{ onClose: () => void; onSave: (transcript: string) => Promise<void> }>) {
  const form = useSchemaForm(transcriptSchema, { defaultValues: { transcript: '' }, onSubmit: ({ transcript }) => onSave(transcript) });
  return (
    <FormDialog
      title="Paste transcript"
      description="Paste what was said on the call (from your phone or notes). It is saved to this call so it can be summarised."
      submitLabel="Save transcript"
      form={form}
      onClose={onClose}
    >
      <FormText name="transcript" label="Transcript" multiline minRows={6} />
    </FormDialog>
  );
}

function RecordingLink({ onClose, onSave }: Readonly<{ onClose: () => void; onSave: (url: string) => Promise<void> }>) {
  const form = useSchemaForm(recordingSchema, { defaultValues: { url: '' }, onSubmit: ({ url }) => onSave(url) });
  return (
    <FormDialog
      title="Add recording link"
      description="Paste the link of the call recording. Then the transcript can be made from it."
      submitLabel="Save link"
      form={form}
      onClose={onClose}
    >
      <FormText name="url" label="Recording link" placeholder="https://" />
    </FormDialog>
  );
}

function Transcript({ log, onChanged }: Readonly<{ log: CommLog; onChanged: (l: CommLog) => void }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const [pasting, setPasting] = useState(false);
  const [linking, setLinking] = useState(false);
  const ask = async () => {
    setBusy(true);
    try {
      onChanged(await requestTranscript(org.slug, log.id));
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  const segs = log.transcriptSegments;
  if (segs.length > 0 || log.transcript) {
    return (
      <Stack spacing={0.5}>
        <Typography variant="subtitle2">Transcript</Typography>
        {segs.length > 0
          ? segs.map((s) => <Typography key={s.seq} variant="body2"><strong>{s.speaker === 'AGENT' ? 'You' : 'Contact'}: </strong>{s.text}</Typography>)
          : <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{log.transcript}</Typography>}
      </Stack>
    );
  }
  const label = log.transcriptStatus === 'PENDING' ? 'Transcript pending' : log.transcriptStatus === 'FAILED' ? 'Transcript failed' : 'Transcript not requested';
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
      <Typography variant="body2" color="text.secondary">{label}</Typography>
      {!log.recordingUrl && <Typography variant="body2" color="text.secondary">· No recording yet</Typography>}
      {log.transcriptStatus !== 'PENDING' && !log.live && (
        <Button size="small" disabled={busy} onClick={() => void ask()}>{log.transcriptStatus === 'FAILED' ? 'Retry transcript' : 'Get transcript'}</Button>
      )}
      {!log.recordingUrl && !log.live && <Button size="small" onClick={() => setLinking(true)}>Add recording link</Button>}
      {!log.live && <Button size="small" onClick={() => setPasting(true)}>Paste transcript</Button>}
      {linking && (
        <RecordingLink onClose={() => setLinking(false)} onSave={async (url) => { onChanged(await setRecording(org.slug, log.id, url)); setLinking(false); }} />
      )}
      {pasting && (
        <PasteTranscript onClose={() => setPasting(false)} onSave={async (text) => { onChanged(await saveTranscript(org.slug, log.id, text)); setPasting(false); }} />
      )}
    </Stack>
  );
}

function Summary({ log, onChanged }: Readonly<{ log: CommLog; onChanged: (l: CommLog) => void }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const s = log.summary;
  const run = async (force: boolean) => {
    setBusy(true);
    try {
      const next = await summarize(org.slug, log.id, force);
      onChanged(next);
      if (next.summary.status === 'READY') notifySuccess('Summary ready.');
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  const hasTranscript = log.transcriptSegments.length > 0 || Boolean(log.transcript.trim());
  return (
    <Card
      title="AI summary"
      action={!log.live && hasTranscript ? (
        <Button size="small" disabled={busy || s.status === 'PENDING'} onClick={() => void run(s.status === 'READY' || s.status === 'FAILED')}>
          {s.status === 'FAILED' ? 'Retry summary' : s.status === 'READY' ? 'Regenerate' : 'Generate summary'}
        </Button>
      ) : undefined}
    >
      {(busy || s.status === 'PENDING') && <Typography variant="body2" color="text.secondary">Summarising the call…</Typography>}
      {!busy && s.status === 'FAILED' && <Typography variant="body2" color="error">Summary failed{s.error ? `: ${s.error}` : ''}</Typography>}
      {!busy && s.status === 'NONE' && <Typography variant="body2" color="text.secondary">{hasTranscript ? 'No summary yet.' : 'A summary needs the call transcript.'}</Typography>}
      {s.status === 'READY' && (
        <Stack spacing={1}>
          <Typography variant="body2">{s.text}</Typography>
          <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', gap: 1 }}>
            {s.sentiment && <StatusChip label={`Sentiment: ${s.sentiment.toLowerCase()}`} tone={SENTIMENT_TONE[s.sentiment] ?? 'neutral'} />}
            {s.reminderId && <StatusChip label="Follow-up reminder created" tone="good" />}
          </Stack>
          {s.outcome && <Typography variant="body2"><strong>Outcome: </strong>{s.outcome}</Typography>}
          {s.keyPoints.length > 0 && (
            <>
              <Typography variant="subtitle2">Key points</Typography>
              <Stack component="ul" sx={{ m: 0, pl: 2.5 }}>{s.keyPoints.map((k) => <Typography component="li" variant="body2" key={k}>{k}</Typography>)}</Stack>
            </>
          )}
          {s.followUps.length > 0 && (
            <>
              <Typography variant="subtitle2">Follow-ups</Typography>
              <Stack component="ul" sx={{ m: 0, pl: 2.5 }}>{s.followUps.map((k) => <Typography component="li" variant="body2" key={k}>{k}</Typography>)}</Stack>
            </>
          )}
        </Stack>
      )}
    </Card>
  );
}

/** What somebody wrote to us. It is plain text: the server keeps no HTML of it. */
function Letter({ log }: Readonly<{ log: CommLog }>) {
  const [open, setOpen] = useState(false);
  const files = log.attachments ?? [];
  return (
    <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>
      {log.body && <Button size="small" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? 'Hide the email' : 'Read the email'}</Button>}
      {open && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{log.body}</Typography>}
      {files.length > 0 && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>Attached, in the mailbox: {files.join(', ')}</Typography>}
    </Stack>
  );
}

/** What the AI did in the CRM while it talked, step by step. */
function Steps({ steps }: Readonly<{ steps: CallStep[] }>) {
  return (
    <Stack spacing={0.5}>
      <Typography variant="subtitle2">What the AI did on the call</Typography>
      <Stack component="ul" aria-label="Steps of the call" sx={{ m: 0, pl: 2.5 }}>
        {steps.map((s) => (
          <Typography component="li" variant="body2" key={`${s.at}-${s.step}`} color={s.ok ? undefined : 'error'} sx={{ overflowWrap: 'anywhere' }}>
            {s.result || s.what}{s.note ? ` “${s.note}”` : ''} <Typography component="span" variant="caption" color="text.secondary">{s.workflow} · {formatDateTime(s.at)}</Typography>
          </Typography>
        ))}
      </Stack>
    </Stack>
  );
}

export function CommRow({ log, onChanged, onSent }: Readonly<{ log: CommLog; onChanged: (l: CommLog) => void; onSent: () => void }>) {
  const [talking, setTalking] = useState(false);
  const call = log.type === 'CALL';
  const received = log.direction === 'INBOUND';
  return (
    <Card>
      <Stack spacing={1}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
          {call ? <CallOutlined fontSize="small" aria-label="Call" /> : <EmailOutlined fontSize="small" aria-label="Email" />}
          <Typography variant="subtitle2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>
            {call ? `Call to ${log.contactValue}` : log.subject || '(no subject)'}
          </Typography>
          <StatusChip label={STATUS_LABEL[log.status] ?? log.status} tone={STATUS_TONE[log.status] ?? 'neutral'} />
          {(log.providerName || log.callProvider) && <Chip size="small" variant="outlined" label={log.providerName || log.callProvider} />}
        </Stack>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
          <Typography variant="body2" color="text.secondary">
            {received ? 'From ' : ''}{log.contactName ? `${log.contactName} · ` : ''}{log.contactValue} · {formatDateTime(log.createdAt)}{log.createdBy && !received ? ` · by ${log.createdBy}` : ''}
          </Typography>
          {!call && <EmailStatusBadge email={log.contactValue} />}
        </Stack>
        {received && <Letter log={log} />}
        {!call && <div><Button size="small" onClick={() => setTalking(true)}>Conversation and answer</Button></div>}
        {talking && <ConversationDialog log={log} onClose={() => setTalking(false)} onSent={onSent} />}
        {log.status === 'FAILED' && log.errorMessage && <Typography variant="body2" color="error">{log.errorMessage}</Typography>}
        {call && (
          <Stack spacing={1}>
            <Typography variant="body2" color="text.secondary">
              {log.fromNumber ? `From ${log.fromNumber} · ` : ''}Cost: {costText(log)}
              {log.talkSeconds != null ? ` · Talked ${clock(log.talkSeconds)}` : ''}
              {log.billedSeconds !== null ? ` · Billed ${log.billedSeconds}s` : ''}
              {log.hangupCause ? ` · Ended: ${log.hangupCause}` : ''}
            </Typography>
            {log.recordingUrl && (
              <Stack spacing={0.5}>
                <audio controls src={log.recordingUrl} aria-label="Play recording" style={{ width: '100%' }} />
                <Link href={log.recordingUrl} target="_blank" rel="noopener noreferrer" variant="body2">Open recording</Link>
              </Stack>
            )}
            {Boolean(log.steps?.length) && <Steps steps={log.steps!} />}
            <Transcript log={log} onChanged={onChanged} />
            <Summary log={log} onChanged={onChanged} />
          </Stack>
        )}
      </Stack>
    </Card>
  );
}

type Kind = '' | 'EMAIL' | 'CALL';

export function CommsTab({ leadId, refreshKey = 0 }: Readonly<{ leadId: string; refreshKey?: number }>) {
  const { org } = usePortal();
  const [kind, setKind] = useState<Kind>('');
  const [search, setSearch] = useState('');
  const q = useDebounced(search, 300);
  const [page, setPage] = useState<CommPage | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [tick, setTick] = useState(0);
  const reload = useCallback(() => setTick((t) => t + 1), []);

  useEffect(() => {
    const c = new AbortController();
    listComms(org.slug, commsQuery({ lead: leadId, type: kind, search: q }), c.signal)
      .then((p) => { setPage(p); setError(null); })
      .catch((e: unknown) => { if (!c.signal.aborted) setError(e instanceof Error ? e : new Error(String(e))); });
    return () => c.abort();
  }, [org.slug, leadId, kind, q, tick, refreshKey]);

  const forLead = (data: unknown) => (data as { lead?: string } | null)?.lead === leadId;
  useOrgStream({ 'crm.comms': (d) => { if (forLead(d)) reload(); }, 'crm.call': (d) => { if (forLead(d)) reload(); } }, { onResync: reload });

  const replace = (l: CommLog) => setPage((p) => ({ ...p!, items: p!.items.map((x) => (x.id === l.id ? l : x)) }));

  if (!page && error) return <Problem error={error} retry={reload} />;
  if (!page) return <Loading />;
  const all = page.counts.EMAIL + page.counts.CALL;
  const chip = (value: Kind, label: string) => (
    <Chip label={label} color={kind === value ? 'primary' : 'default'} variant={kind === value ? 'filled' : 'outlined'} onClick={() => setKind(value)} aria-pressed={kind === value} />
  );
  return (
    <Stack spacing={2}>
      <Stack spacing={0.25}>
        <Typography variant="h2" component="h2">Communication Log</Typography>
        <Typography variant="body2" color="text.secondary">Every email and call sent to this lead from the CRM and the emails they sent, with call transcripts and AI summaries.</Typography>
      </Stack>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: { sm: 'center' } }}>
        <Stack direction="row" spacing={1} sx={{ flexGrow: 1 }}>
          {chip('', `All (${all})`)}
          {chip('EMAIL', `Email (${page.counts.EMAIL})`)}
          {chip('CALL', `Call (${page.counts.CALL})`)}
        </Stack>
        <TextField size="small" label="Search calls and emails" value={search} onChange={(e) => setSearch(e.target.value)} />
      </Stack>
      {error && <Problem error={error} retry={reload} />}
      {page.items.length === 0
        ? <Empty>No communication yet. Email or call from the actions above to start the log.</Empty>
        : page.items.map((l) => <CommRow key={l.id} log={l} onChanged={replace} onSent={reload} />)}
    </Stack>
  );
}
