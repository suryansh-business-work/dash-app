/** The log pages: emails, WhatsApp messages, Slack messages, sign-in codes, calls and what happened during calls. */
import { SectionHeader, sectionPath, useApi, useDebounced, usePortal, type Module } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { callStatsPath, slackSummaryPath, str, type CallStats, type SlackSummary } from './api.ts';
import { CallDetail } from './CallDetail.tsx';
import { CodeActions, CodeDetail } from './Codes.tsx';
import { BucketBars, count } from './common.tsx';
import { LogTable } from './LogTable.tsx';
import { MessageDetail } from './MessageDetail.tsx';

type Page = Readonly<{ title: string }>;

const useModule = (id: string): Module => usePortal().definition.modules.find((m) => m.id === id)!;

function LogPage({ title, description, actions, children }: Readonly<{ title: string; description: string; actions?: ReactNode; children: ReactNode }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={description} actions={actions} />
      {children}
    </Stack>
  );
}

export function EmailLogs({ title }: Page) {
  return (
    <LogPage title={title} description="Every email the organization sent or tried to send: what was skipped and why, what failed and the provider's reason.">
      <LogTable
        module={useModule('messages')} tableId="communications.email-logs" label="Emails" pinned={{ channel: 'email' }}
        tabs={['scheduled', 'queued', 'sending', 'held', 'sent', 'delivered', 'read', 'skipped', 'failed', 'cancelled']} filters={['category', 'origin']}
        columns={['recipient', 'subject', 'template', 'status', 'category', 'sentAt']} retry
        detail={(r, refresh) => <MessageDetail key={r.id} record={r} onChanged={refresh} />} empty="No emails yet."
      />
    </LogPage>
  );
}

export function WhatsappLogs({ title }: Page) {
  return (
    <LogPage title={title} description="Every WhatsApp message: the template, whether it was delivered and read, what it cost, and why one failed.">
      <LogTable
        module={useModule('messages')} tableId="communications.whatsapp-logs" label="WhatsApp messages" pinned={{ channel: 'whatsapp' }}
        tabs={['scheduled', 'queued', 'sending', 'held', 'sent', 'delivered', 'read', 'skipped', 'failed', 'cancelled']} filters={['category', 'origin']}
        columns={['recipient', 'template', 'status', 'category', 'cost', 'sentAt', 'readAt']} retry
        detail={(r, refresh) => <MessageDetail key={r.id} record={r} onChanged={refresh} />} empty="No WhatsApp messages yet."
      />
    </LogPage>
  );
}

const ORIGINS: Record<string, string> = { manual: 'By hand', support: 'Support', finance: 'Finance', onboarding: 'Onboarding', incidents: 'Incidents', automation: 'Automations' };

export function SlackLogs({ title }: Page) {
  const { org } = usePortal();
  const summary = useApi<SlackSummary>(slackSummaryPath(org.slug));
  return (
    <LogPage
      title={title} description="Every alert and message for Slack, where it came from and whether it arrived."
      actions={<Button component={RouterLink} to={sectionPath(org.slug, 'slack')}>Change where alerts go</Button>}
    >
      {summary.data && summary.data.by_origin.length > 0 && <BucketBars items={summary.data.by_origin} label="Where messages came from" name={(k) => ORIGINS[k] ?? k} />}
      <LogTable
        module={useModule('slack-messages')} tableId="communications.slack-logs" label="Slack messages"
        tabs={['queued', 'sent', 'failed', 'draft']} filters={['origin']} columns={['title', 'channel', 'origin', 'status', 'sentAt', 'error']}
        empty="No Slack messages yet."
      />
    </LogPage>
  );
}

export function OtpLogs({ title }: Page) {
  const [sent, setSent] = useState(0);
  return (
    <LogPage
      title={title} description="One-time codes: who asked, how the code went out and whether it was verified. The codes themselves are never kept."
      actions={<CodeActions onSent={() => setSent((n) => n + 1)} />}
    >
      <LogTable
        key={sent} detail={(r) => <CodeDetail key={r.id} record={r} />}
        module={useModule('otp-logs')} tableId="communications.otp-logs" label="Sign-in codes"
        tabs={['queued', 'sent', 'verified', 'failed', 'expired']} filters={['channel']}
        columns={['identifier', 'purpose', 'channel', 'status', 'verified', 'retries', 'requestedAt']} empty="No code was asked for yet."
      />
    </LogPage>
  );
}

export function Calls({ title }: Page) {
  const { org } = usePortal();
  const [carrier, setCarrier] = useState('');
  const [numbers, setNumbers] = useState({ phone: '', fromNumber: '' });
  // Numbers are kept without spaces, and matched whole.
  const { phone, fromNumber } = useDebounced(numbers, 400);
  const number = (key: keyof typeof numbers, label: string) => (
    <TextField size="small" type="tel" label={label} placeholder="+919876543210" value={numbers[key]} onChange={(e) => setNumbers({ ...numbers, [key]: e.target.value.replace(/[\s()-]/g, '') })} sx={{ width: 170 }} />
  );
  const stats = useApi<CallStats>(callStatsPath(org.slug, 366));
  const carriers = (stats.data?.providers ?? []).map((p) => p.provider).filter(Boolean);
  return (
    <LogPage title={title} description="Every call, in and out: who, through which carrier, how long, what it cost, with the recording and transcript.">
      <LogTable
        module={useModule('calls')} tableId="communications.calls" label="Calls" exact={{ provider: carrier, phone, fromNumber }}
        tabs={['ringing', 'in-progress', 'completed', 'busy', 'no-answer', 'failed', 'cancelled']} filters={['direction', 'mode']}
        columns={['contact', 'phone', 'direction', 'fromNumber', 'provider', 'status', 'startedAt', 'durationSeconds']}
        extraFilters={(
          <>
            {carriers.length > 0 && (
              <TextField select size="small" label="Carrier" value={carrier} onChange={(e) => setCarrier(e.target.value)} sx={{ minWidth: 150 }}>
                <MenuItem value="">Any</MenuItem>
                {carriers.map((c) => <MenuItem key={c} value={c}>{c}</MenuItem>)}
              </TextField>
            )}
            {number('phone', 'Their number')}
            {number('fromNumber', 'Calling from')}
          </>
        )}
        detail={(r) => <CallDetail key={r.id} record={r} />} empty="No calls yet."
      />
    </LogPage>
  );
}

export function CallEvents({ title }: Page) {
  return (
    <LogPage title={title} description="What happened during calls: placed, ringing, each answer of the AI with its timing, errors.">
      <LogTable
        module={useModule('call-events')} tableId="communications.call-events" label="Call events" tabField="level"
        tabs={['info', 'warn', 'error']} filters={['kind']} columns={['message', 'call', 'kind', 'level', 'totalMs']}
        detail={(r) => (r.refs?.call ? <Typography variant="body2">Call: {r.refs.call.title}{str(r.values.provider) && ` · ${str(r.values.provider)}`}{typeof r.values.totalMs === 'number' && ` · ${count(r.values.totalMs)} ms`}</Typography> : null)}
        empty="No call events yet."
      />
    </LogPage>
  );
}
