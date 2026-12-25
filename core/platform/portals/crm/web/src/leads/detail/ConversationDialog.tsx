/** One email conversation with a lead: every email in it, oldest first, and an answer that stays in the same conversation. */
import {
  errorMessage, Form, FormFile, formatDateTime, FormSubmit, FormText, Loading, notifyError, notifySuccess, plainTextOf, Problem, useApi, usePortal, useSchemaForm, type FileValue,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { answerSchema } from '../../schemas.ts';
import { AiWrite } from '../../shared/AiWrite.tsx';
import { conversationPath, idsOf, sendEmail, type CommLog, type Conversation } from './api.ts';

function Email({ log }: Readonly<{ log: CommLog }>) {
  const received = log.direction === 'INBOUND';
  const files = log.attachments ?? [];
  return (
    <Paper variant="outlined" component="li" sx={{ p: 1.5, ml: received ? 0 : { sm: 6 }, mr: received ? { sm: 6 } : 0 }}>
      <Typography variant="subtitle2">{received ? log.contactName || log.contactValue : `You to ${log.contactValue}`}</Typography>
      <Typography variant="caption" color="text.secondary">{formatDateTime(log.createdAt)}{log.cc ? ` · Copy to ${log.cc}` : ''}</Typography>
      <Typography variant="body2" sx={{ mt: 1, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{received ? log.body : plainTextOf(log.body.replace(/<br\s*\/?>/g, '\n'))}</Typography>
      {files.length > 0 && <Typography variant="body2" color="text.secondary" sx={{ mt: 1, overflowWrap: 'anywhere' }}>{received ? 'Attached, in the mailbox: ' : 'Attached: '}{files.join(', ')}</Typography>}
    </Paper>
  );
}

function Answer({ log, talk, onSent }: Readonly<{ log: CommLog; talk: Conversation; onSent: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(answerSchema, {
    defaultValues: { cc: talk.cc, text: '', files: [] as FileValue[] },
    onSubmit: async ({ cc, text, files }) => {
      try {
        const sent = await sendEmail(org.slug, log.lead, { to: talk.to, contactName: talk.contactName, cc, mode: 'text', subject: '', body: text, files: idsOf(files), answers: log.id });
        notifySuccess(sent.message);
        onSent();
      } catch (e) {
        notifyError(errorMessage(e));
      }
    },
  });
  return (
    <Form form={form} label="Answer" spacing={1.5}>
      <Typography variant="subtitle2">Answer to {talk.to}</Typography>
      <FormText name="cc" label="Copy to (optional)" />
      <AiWrite lead={log.lead} channel="email" answers={log.id} talking onText={(text) => form.setValue('text', text, { shouldValidate: true })} />
      <FormText name="text" label="Message" multiline minRows={4} />
      <FormFile name="files" label="Files" multiple maxSizeMb={7} />
      <div><FormSubmit color="primary" busyLabel="Sending…">Send the answer</FormSubmit></div>
    </Form>
  );
}

export function ConversationDialog({ log, onClose, onSent }: Readonly<{ log: CommLog; onClose: () => void; onSent: () => void }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Conversation>(conversationPath(org.slug, log.id));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="conversation">
      <DialogTitle id="conversation" sx={{ overflowWrap: 'anywhere' }}>{log.subject || '(no subject)'}</DialogTitle>
      <DialogContent dividers>
        {!data && !error && <Loading />}
        {error && !data && <Problem error={error} retry={reload} />}
        {data && (
          <Stack spacing={2}>
            <Stack component="ul" aria-label="Emails" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>{data.messages.map((m) => <Email key={m.id} log={m} />)}</Stack>
            <Answer log={log} talk={data} onSent={() => { onSent(); onClose(); }} />
          </Stack>
        )}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
