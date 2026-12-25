/**
 * Calls beside click-to-call, on the lead page and across the CRM: "Call on my phone" (dial on this phone, then log how
 * it went once), "AI Call" (the AI voice agent calls the lead with a call prompt or workflow), and the incoming-call
 * window that shows who is ringing the organization's number with Answered / Missed and a link to the lead.
 */
import {
  errorMessage, FloatingWindow, FormDialog, FormNumber, FormSelect, FormText, notifyError, notifySuccess, useApi, useOrgStream, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import PhoneInTalkOutlined from '@mui/icons-material/PhoneInTalkOutlined';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { crmPath } from '../../api.ts';
import { CallPromptDialog } from '../../data/CallPrompts.tsx';
import { listCallPrompts, type CallPrompt } from '../../data/api.ts';
import type { CommLog } from './api.ts';
import {
  aiCallSchema, DIRECTIONS, incomingOutcome, logPhoneCall, OUTCOMES, phoneCallSchema, startAiCall, telHref, type CallWorkflow, type Ringing,
} from './callingApi.ts';

export type PhoneTarget = { leadId: string; leadName: string; to: string; contactName?: string };

let made = 0;
/** One id per call, so logging the same call twice keeps one entry. */
const newCallId = () => {
  made += 1;
  return `web-${Date.now().toString(36)}-${made}`;
};

/** Dial on this phone, then say how the call went; the lead's timeline gets one entry. */
export function PhoneCallDialog({ target, onClose, onLogged }: Readonly<{ target: PhoneTarget; onClose: () => void; onLogged: (log: CommLog) => void }>) {
  const { org } = usePortal();
  const [callId] = useState(newCallId);
  const form = useSchemaForm(phoneCallSchema, {
    defaultValues: { number: target.to, direction: 'OUTBOUND', outcome: 'COMPLETED', minutes: 0, note: '' },
    onSubmit: async (v) => onLogged(await logPhoneCall(org.slug, {
      clientCallId: callId, number: v.number, direction: v.direction, outcome: v.outcome, durationSeconds: Math.round(v.minutes * 60),
      lead: target.leadId, contactName: target.contactName, note: v.note,
    })),
  });
  return (
    <FormDialog title={`Call on my phone · ${target.leadName}`} submitLabel="Log call" form={form} onClose={onClose}>
      <Button variant="outlined" startIcon={<PhoneInTalkOutlined />} href={telHref(form.watch('number'))}>Dial {form.watch('number')}</Button>
      <Typography variant="caption" color="text.secondary">Your phone places the call. When it ends, say how it went; it is saved on the lead&apos;s timeline once.</Typography>
      <FormText name="number" label="Number" required />
      <FormSelect name="direction" label="Who called" options={[...DIRECTIONS]} />
      <FormSelect name="outcome" label="How it went" options={[...OUTCOMES]} />
      <FormNumber name="minutes" label="Minutes talked" />
      <FormText name="note" label="Note" multiline minRows={2} />
    </FormDialog>
  );
}

/** The AI voice agent calls the lead, with a call prompt, a workflow or a goal written here. */
export function AiCallDialog({ target, onClose, onStarted }: Readonly<{ target: PhoneTarget; onClose: () => void; onStarted: (log: CommLog) => void }>) {
  const { org } = usePortal();
  const [prompts, setPrompts] = useState<CallPrompt[]>([]);
  const [writing, setWriting] = useState(false);
  const load = useCallback(() => {
    listCallPrompts(org.slug, { search: '', page: 1, pageSize: 100, sort: null, filters: [] }).then((p) => setPrompts(p.rows)).catch(() => setPrompts([]));
  }, [org.slug]);
  useEffect(load, [load]);
  const workflows = useApi<{ workflows: CallWorkflow[] }>(`${crmPath(org.slug)}/call-workflows`);
  const form = useSchemaForm(aiCallSchema, {
    defaultValues: { to: target.to, prompt: '', workflow: '', goal: '', firstMessage: '', voice: '' },
    onSubmit: async (v) => {
      const log = await startAiCall(org.slug, { lead: target.leadId, to: v.to, contactName: target.contactName, prompt: v.prompt, workflow: v.workflow, goal: v.goal, firstMessage: v.firstMessage, voice: v.voice || undefined });
      if (log.status === 'FAILED') throw new Error(log.errorMessage || 'The AI call could not start.');
      onStarted(log);
    },
  });
  const promptOptions = prompts.filter((p) => p.active).map((p) => ({ value: p.id, label: p.name }));
  const workflowOptions = (workflows.data?.workflows ?? []).filter((w) => w.active).map((w) => ({ value: w.id, label: w.name }));
  return (
    <>
      <FormDialog title={`AI Call · ${target.leadName}`} submitLabel="Start AI call" form={form} onClose={onClose}>
        <Alert severity="info">The AI voice agent set up in Integrations makes the call. Its recording, transcript and summary land on the lead&apos;s timeline.</Alert>
        <FormText name="to" label="Call to" required />
        <FormSelect name="prompt" label="Call prompt" none="None" options={promptOptions} />
        <Button size="small" sx={{ alignSelf: 'flex-start' }} onClick={() => setWriting(true)}>New call prompt</Button>
        <FormText name="goal" label="Goal of the call" multiline minRows={2} hint="What the AI should find out or agree; needed when no call prompt is picked." />
        <MoreFields title={t('More options')}>
          <Stack spacing={2.5}>
            <FormSelect name="workflow" label="Call workflow" none="Every active workflow" options={workflowOptions} />
            <FormText name="firstMessage" label="First sentence" hint="Optional: what the AI says when they pick up." />
            <FormText name="voice" label="Voice id" hint="Optional: another voice for this call, by its id at the voice provider. Empty: the voice set in Integrations." />
          </Stack>
        </MoreFields>
      </FormDialog>
      {writing && <CallPromptDialog prompt={null} onClose={() => setWriting(false)} onSaved={() => { setWriting(false); load(); }} />}
    </>
  );
}

/** Shows who is calling the organization's number, while it rings. */
export function IncomingCalls() {
  const { org } = usePortal();
  const [ringing, setRinging] = useState<Ringing | null>(null);
  useOrgStream({ 'crm.incoming-call': (d) => setRinging(d as Ringing) });
  if (!ringing) return null;
  const answer = async (outcome: 'ANSWERED' | 'MISSED') => {
    try {
      await incomingOutcome(org.slug, ringing.log!, outcome);
      notifySuccess(outcome === 'ANSWERED' ? 'Call saved as answered' : 'Call saved as missed');
      setRinging(null);
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <FloatingWindow title="Incoming call" icon={<PhoneInTalkOutlined fontSize="small" />} onClose={() => setRinging(null)} width={340} height={240}>
      <Stack spacing={1.25} sx={{ p: 1.5 }}>
        <Typography variant="h6">{ringing.name || 'Unknown caller'}</Typography>
        <Typography variant="body2" color="text.secondary">{ringing.from} is calling {ringing.to}</Typography>
        {ringing.lead
          ? <Link component={RouterLink} to={`/o/${encodeURIComponent(org.slug)}/leads/${encodeURIComponent(ringing.lead)}`}>Open lead</Link>
          : <Typography variant="body2">No lead has this number yet.</Typography>}
        {ringing.log && (
          <Stack direction="row" spacing={1}>
            <Button variant="contained" onClick={() => void answer('ANSWERED')}>Answered</Button>
            <Button variant="outlined" color="inherit" onClick={() => void answer('MISSED')}>Missed</Button>
          </Stack>
        )}
      </Stack>
    </FloatingWindow>
  );
}
