/**
 * A first email in several versions: what is offered, what the email should do and the tones; the AI writes one version
 * per tone. They stay as drafts of the lead: reword one, ask for a change, throw it away, or take it into the compose
 * window, which marks it sent.
 */
import {
  errorMessage, Form, formatDateTime, FormCheckboxes, FormSubmit, FormText, Loading, notifyError, Problem, StatusChip, useApi, useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { coldEmailsSchema } from '../../schemas.ts';
import { coldPath, removeCold, rewriteCold, saveCold, writeCold, type ColdEmail, type ColdEmails as Drafts } from './api.ts';

const named = (tone: string) => tone.charAt(0).toUpperCase() + tone.slice(1);

function Draft({ org, lead, draft, onUse, onChanged }: Readonly<{ org: string; lead: string; draft: ColdEmail; onUse: (draft: ColdEmail) => void; onChanged: () => void }>) {
  const confirm = useConfirm();
  const [subject, setSubject] = useState(draft.subject);
  const [body, setBody] = useState(draft.body);
  const [wish, setWish] = useState('');
  const [busy, setBusy] = useState(false);
  const changed = subject !== draft.subject || body !== draft.body;
  const words = { subject, body };

  const run = async (work: () => Promise<ColdEmail | void>) => {
    setBusy(true);
    try {
      const now = await work();
      if (now) {
        setSubject(now.subject);
        setBody(now.body);
      }
      onChanged();
      return true;
    } catch (error) {
      notifyError(errorMessage(error));
      return false;
    } finally {
      setBusy(false);
    }
  };
  /** The AI changes what is on the screen, so a rewording is kept first. */
  const rewrite = async () => {
    const done = await run(async () => {
      if (changed) await saveCold(org, lead, draft.id, words);
      return rewriteCold(org, lead, draft.id, wish.trim());
    });
    if (done) setWish('');
  };
  const use = async () => {
    if (!changed || await run(() => saveCold(org, lead, draft.id, words))) onUse({ ...draft, ...words });
  };
  const remove = async () => {
    if (await confirm({ title: 'Delete this draft?', confirmLabel: 'Delete', destructive: true })) await run(async () => { await removeCold(org, lead, draft.id); });
  };

  return (
    <Paper variant="outlined" sx={{ p: 1.5 }} role="group" aria-label={`${named(draft.tone)} version`}>
      <Stack spacing={1.5}>
        <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
          <Typography variant="subtitle2">{named(draft.tone)}</Typography>
          {draft.sentAt && <StatusChip label={`Sent ${formatDateTime(draft.sentAt)}`} tone="good" />}
          <Typography variant="caption" color="text.secondary">{draft.by}, {formatDateTime(draft.createdAt)}</Typography>
        </Stack>
        <TextField label="Subject" value={subject} onChange={(e) => setSubject(e.target.value)} fullWidth disabled={busy} slotProps={{ htmlInput: { maxLength: 200 } }} />
        <TextField label="Message" value={body} onChange={(e) => setBody(e.target.value)} fullWidth multiline minRows={4} maxRows={14} disabled={busy} />
        {!draft.sentAt && (
          <Stack direction="row" spacing={1}>
            <TextField label="Ask for a change" placeholder="Shorter, mention the terrace" value={wish} onChange={(e) => setWish(e.target.value)} fullWidth disabled={busy} slotProps={{ htmlInput: { maxLength: 500 } }} />
            <Button color="inherit" variant="outlined" onClick={() => void rewrite()} disabled={busy || !wish.trim()}>Rewrite</Button>
          </Stack>
        )}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <Button variant="contained" onClick={() => void use()} disabled={busy}>Use this one</Button>
          {changed && <Button color="inherit" variant="outlined" onClick={() => void run(() => saveCold(org, lead, draft.id, words))} disabled={busy}>Save draft</Button>}
          <Button color="error" onClick={() => void remove()} disabled={busy}>Delete</Button>
        </Stack>
      </Stack>
    </Paper>
  );
}

function Writer({ org, lead, drafts, onWritten }: Readonly<{ org: string; lead: string; drafts: Drafts; onWritten: () => void }>) {
  const last = drafts.items[0];
  const form = useSchemaForm(coldEmailsSchema, {
    defaultValues: { offer: last?.offer ?? '', brief: last?.brief ?? '', tones: ['friendly', 'direct', 'helpful'] },
    onSubmit: async (ask) => {
      await writeCold(org, lead, ask);
      onWritten();
    },
  });
  return (
    <Form form={form} spacing={1.5}>
      <FormText name="offer" label="What we offer" multiline minRows={2} required />
      <FormText name="brief" label="What the email should do" hint="For example: ask for a 15 minute call next week" required />
      <FormCheckboxes name="tones" label="Tones" hint="One version each, at most 4" options={drafts.tones.map((tone) => ({ value: tone, label: named(tone) }))} />
      <FormSubmit busyLabel="Writing…" sx={{ alignSelf: 'flex-start' }}>Write versions</FormSubmit>
    </Form>
  );
}

export function ColdEmails({ leadId, leadName, onUse, onClose }: Readonly<{ leadId: string; leadName: string; onUse: (draft: ColdEmail) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const drafts = useApi<Drafts>(coldPath(org.slug, leadId));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="cold-title">
      <DialogTitle id="cold-title">Write to {leadName} with AI</DialogTitle>
      <DialogContent dividers>
        {drafts.loading && !drafts.data && <Loading />}
        {drafts.error && !drafts.data && <Problem error={drafts.error} retry={drafts.reload} />}
        {drafts.data && (
          <Stack spacing={2}>
            <Typography variant="body2" color="text.secondary">The AI reads what the CRM knows about this lead: its details, website pages, logs and earlier emails. Nothing is sent until you send it.</Typography>
            <Writer org={org.slug} lead={leadId} drafts={drafts.data} onWritten={drafts.reload} />
            {drafts.data.items.map((draft) => <Draft key={draft.id} org={org.slug} lead={leadId} draft={draft} onUse={onUse} onChanged={drafts.reload} />)}
          </Stack>
        )}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
