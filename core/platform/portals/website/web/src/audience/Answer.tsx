/** The answer to a visitor's request: what they were told, and the form that tells them by email. */
import { FormDate, FormDialog, FormText, FormTime, notifySuccess, rules, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { post, txt, type Rec } from '../api.ts';
import { day, Row, saving, useSite } from '../common.tsx';

const REPLY = y.object({
  text: rules.text(4000).test('something', 'Write an answer or give a date', (v, { parent }) => Boolean(v || parent.date || parent.time)),
  date: rules.day().when('time', ([time], s) => (time ? s.required('Choose the day of this time') : s)),
  time: rules.text(5),
});

export function Answer({ submission, onSent }: Readonly<{ submission: Rec; onSent: () => void }>) {
  const [open, setOpen] = useState(false);
  const given = txt(submission, 'answeredAt');
  const when = [day(txt(submission, 'answerDate')), txt(submission, 'answerTime')].filter(Boolean).join(', ');
  return (
    <Stack spacing={0.5} component="section" aria-label="Answer" sx={{ alignItems: 'flex-start' }}>
      <Typography variant="subtitle2" component="h3">Answer</Typography>
      {when && <Typography variant="body2" sx={{ fontWeight: 600 }}>{when}</Typography>}
      {txt(submission, 'answer') && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{txt(submission, 'answer')}</Typography>}
      <Typography variant="body2" color="text.secondary">{given ? `Sent on ${day(given)} by ${txt(submission, 'answeredBy')}.` : 'Nobody answered this yet.'}</Typography>
      {txt(submission, 'status') !== 'spam' && <Button variant="contained" size="small" onClick={() => setOpen(true)}>{given ? 'Answer again' : 'Answer or give a date'}</Button>}
      {open && <AnswerDialog submission={submission} onClose={() => setOpen(false)} onSent={onSent} />}
    </Stack>
  );
}

function AnswerDialog({ submission, onClose, onSent }: Readonly<{ submission: Rec; onClose: () => void; onSent: () => void }>) {
  const { org } = useSite();
  const form = useSchemaForm(REPLY, {
    defaultValues: { text: '', date: txt(submission, 'answerDate'), time: txt(submission, 'answerTime') },
    onSubmit: async (values) => {
      await saving(post(org, `submissions/${encodeURIComponent(submission.id)}/reply`, { ...values, version: submission.version }), 'Someone else changed this message. Reload to see it.');
      notifySuccess(`${txt(submission, 'name')} gets your answer by email.`);
      onSent();
    },
  });
  return (
    <FormDialog title={`Answer ${txt(submission, 'name')}`} description={`It goes to ${txt(submission, 'email')} by email at once.`} submitLabel="Send" onClose={onClose} form={form}>
      <FormText name="text" label="Your answer" multiline minRows={4} hint="An empty line starts a new paragraph. Leave it empty when a date says it all." />
      <Row>
        <FormDate name="date" label="Date for the visitor" />
        <FormTime name="time" label="Time" />
      </Row>
    </FormDialog>
  );
}
