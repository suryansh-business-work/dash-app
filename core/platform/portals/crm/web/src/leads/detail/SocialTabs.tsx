/**
 * Read-only tabs fed by other portals' records: Social chats (direct-message threads from Marketing's social inbox
 * matched to the lead by handle, phone, email or a marketing lead link; network, participant, last message, the AI's
 * score, label and reason, above them the chats Marketing passed on as this lead; "Score chats" asks the AI to read the new messages; open shows the messages) and Form responses (website form submissions matched by the lead's contact emails).
 */
import { Card, Empty, errorMessage, formatDateTime, Loading, notifyError, notifySuccess, Problem, StatusChip, useApi, usePortal, type Tone } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  formResponsesPath, scoreSocialChats, socialPath, socialThreadPath,
  type ChatLabel, type FormResponse, type PassedChat, type SocialThread, type SocialThreadDetail,
} from './tabsApi.ts';

export const NETWORK_LABEL: Record<string, string> = { instagram: 'Instagram', facebook: 'Facebook', threads: 'Threads', youtube: 'YouTube', linkedin: 'LinkedIn', x: 'X' };
export const CHAT_LABEL: Record<ChatLabel, { label: string; tone: Tone }> = {
  HOT_LEAD: { label: 'Hot lead', tone: 'good' },
  INTERESTED: { label: 'Interested', tone: 'info' },
  SUPPORT: { label: 'Support', tone: 'warn' },
  COMPLAINT: { label: 'Complaint', tone: 'bad' },
  GENERAL: { label: 'General', tone: 'neutral' },
  SPAM: { label: 'Spam', tone: 'neutral' },
};
/** The chip for a thread: "Score 82 · Hot lead", or the label alone before the AI read it. */
export function chatChip(t: Pick<SocialThread, 'score' | 'label'>): { label: string; tone: Tone } {
  const l = CHAT_LABEL[t.label] ?? CHAT_LABEL.GENERAL;
  return { label: t.score === null ? l.label : `Score ${t.score} · ${l.label}`, tone: l.tone };
}

const MATCH_LABEL: Record<string, string> = { HANDLE: 'handle', PHONE: 'phone', EMAIL: 'email', MARKETING_LEAD: 'marketing lead' };

function ThreadDialog({ leadId, thread, onClose }: Readonly<{ leadId: string; thread: SocialThread; onClose: () => void }>) {
  const { org } = usePortal();
  const data = useApi<SocialThreadDetail>(socialThreadPath(org.slug, leadId, thread.id));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="chat-title">
      <DialogTitle id="chat-title">{thread.participant || thread.participantHandle} · {NETWORK_LABEL[thread.network] ?? thread.network}</DialogTitle>
      <DialogContent dividers>
        {data.loading && !data.data && <Loading />}
        {data.error && !data.data && <Problem error={data.error} retry={data.reload} />}
        {data.data && (
          <Stack spacing={1}>
            {data.data.messages.map((m) => (
              <Paper key={m.id} variant="outlined" sx={{ p: 1, alignSelf: m.fromUs ? 'flex-end' : 'flex-start', maxWidth: '85%', bgcolor: m.fromUs ? 'action.selected' : 'background.paper' }}>
                <Typography variant="caption" color="text.secondary">{m.fromUs ? `From us${m.by ? ` · ${m.by}` : ''}` : 'From them'}{m.at ? ` · ${formatDateTime(m.at)}` : ''}</Typography>
                <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{m.text}</Typography>
              </Paper>
            ))}
          </Stack>
        )}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

const INTEREST: Record<string, { label: string; tone: Tone }> = { hot: { label: 'Hot', tone: 'good' }, warm: { label: 'Warm', tone: 'info' }, cold: { label: 'Cold', tone: 'neutral' } };

/** A chat Marketing passed on: where it was, how keen its AI found the person, and what they need. */
function Passed({ chat }: Readonly<{ chat: PassedChat }>) {
  const how = INTEREST[chat.interest];
  const score = chat.score === null ? how?.label : [`Score ${chat.score}`, how?.label].filter(Boolean).join(' · ');
  return (
    <Card title="Passed on from Marketing">
      <Stack spacing={0.5}>
        <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 0.75 }}>
          {chat.network && <StatusChip label={NETWORK_LABEL[chat.network] ?? chat.network} />}
          {chat.handle && <Typography variant="subtitle2" sx={{ overflowWrap: 'anywhere' }}>@{chat.handle}</Typography>}
          {score && <StatusChip label={score} tone={how?.tone ?? 'neutral'} />}
        </Stack>
        {chat.need && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{chat.need}</Typography>}
        <Typography variant="caption" color="text.secondary">{[chat.by, formatDateTime(chat.at)].filter(Boolean).join(' · ')}</Typography>
      </Stack>
    </Card>
  );
}

export function SocialChatsTab({ leadId }: Readonly<{ leadId: string }>) {
  const { org } = usePortal();
  const data = useApi<{ threads: SocialThread[]; passedOn?: PassedChat[] }>(socialPath(org.slug, leadId));
  const [open, setOpen] = useState<SocialThread | null>(null);
  const [scoring, setScoring] = useState(false);
  const score = async () => {
    setScoring(true);
    try {
      const r = await scoreSocialChats(org.slug, leadId);
      notifySuccess(r.scored === 0 ? 'Every chat is already scored.' : `Scored ${r.scored} chat${r.scored === 1 ? '' : 's'}.`);
      data.reload();
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setScoring(false);
    }
  };
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const { threads, passedOn = [] } = data.data!;
  return (
    <Stack spacing={1.5}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>Direct messages from the social inbox that match this person’s handle, phone or email. Read only.</Typography>
        {threads.length > 0 && <Button variant="outlined" disabled={scoring} onClick={() => void score()}>{scoring ? 'Scoring…' : 'Score chats'}</Button>}
      </Stack>
      {passedOn.map((c) => <Passed key={`${c.network}-${c.handle}-${c.at}`} chat={c} />)}
      {threads.length === 0 && passedOn.length === 0 && <Empty>No social chats match this person’s handle, phone or email.</Empty>}
      {threads.map((t) => (
        <Card key={t.id}>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: { sm: 'center' } }}>
            <Stack sx={{ flexGrow: 1, minWidth: 0 }} spacing={0.25}>
              <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 0.5 }}>
                <StatusChip label={NETWORK_LABEL[t.network] ?? t.network} />
                <Typography variant="subtitle2">{t.participant || t.participantHandle}</Typography>
                {t.participantHandle && <Typography variant="caption" color="text.secondary">@{t.participantHandle.replace(/^@/, '')}</Typography>}
                <StatusChip {...chatChip(t)} />
                {t.aiStatus === 'PENDING' && <StatusChip label="AI not read yet" />}
                {t.aiFlagged && <StatusChip label={t.aiSeverity ? `Flagged · ${t.aiSeverity}` : 'Flagged'} tone="bad" />}
              </Stack>
              <Typography variant="body2" color="text.secondary" noWrap>{t.lastMessage}</Typography>
              {t.aiReason && <Typography variant="body2">AI: {t.aiReason}</Typography>}
              <Typography variant="caption" color="text.secondary">
                {t.messages} message{t.messages === 1 ? '' : 's'}{t.lastAt ? ` · ${formatDateTime(t.lastAt)}` : ''} · Matched on {t.matchedOn.map((m) => MATCH_LABEL[m] ?? m).join(', ')}
              </Typography>
            </Stack>
            <Button variant="outlined" color="inherit" onClick={() => setOpen(t)}>Open</Button>
          </Stack>
        </Card>
      ))}
      {open && <ThreadDialog leadId={leadId} thread={open} onClose={() => setOpen(null)} />}
    </Stack>
  );
}

export function FormResponsesTab({ leadId }: Readonly<{ leadId: string }>) {
  const { org } = usePortal();
  const data = useApi<{ responses: FormResponse[]; emails: string[] }>(formResponsesPath(org.slug, leadId));
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const { responses, emails } = data.data!;
  return (
    <Stack spacing={1.5}>
      <Typography variant="body2" color="text.secondary">Website form responses matched by email{emails.length ? ` (${emails.join(', ')})` : ''}. Read only.</Typography>
      {emails.length === 0 && <Empty>Add an email to a contact to match form responses.</Empty>}
      {emails.length > 0 && responses.length === 0 && <Empty>No form responses match this lead’s emails.</Empty>}
      {responses.map((r) => (
        <Card key={r.id} title={r.subject || r.formType || 'Form response'} action={r.status ? <StatusChip label={r.status} /> : undefined}>
          <Stack spacing={0.5}>
            <Typography variant="caption" color="text.secondary">
              {[r.name, r.email, r.phone, r.company].filter(Boolean).join(' · ')}{r.receivedAt ? ` · ${formatDateTime(r.receivedAt)}` : ''}
            </Typography>
            {r.formType && <Typography variant="caption" color="text.secondary">Form: {r.formType}</Typography>}
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{r.message}</Typography>
            {r.pageUrl && <Link href={r.pageUrl} target="_blank" rel="noopener noreferrer" variant="caption">{r.pageUrl}</Link>}
          </Stack>
        </Card>
      ))}
    </Stack>
  );
}
