/** A paper from Legal, read and signed here: the typed name is the signature. Legal confirms it a moment later. */
import { DetailDrawer, Form, formatDate, formatDateTime, FormCheckbox, FormSubmit, FormText, initials, KeyValues, notifySuccess, RichTextView, useApi, usePolling, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Divider from '@mui/material/Divider';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Loaded, Said } from './common.tsx';
import { declinePaper, paperPath, signPaper, type Paper, type PaperText } from './desk.ts';
import { declineSchema, signSchema } from './peopleSchemas.ts';

const HTML = /^\s*<(p|h\d?|ul|ol|div|blockquote|table)[\s>]/i;
/** How often a page asks whether Legal confirmed an answer. */
export const CONFIRM_MS = 5000;

/** Legal's wording: rich text as it is, plain text with its lines. */
export function Wording({ text }: Readonly<{ text: string }>) {
  return HTML.test(text) ? <Box sx={{ overflowWrap: 'anywhere' }}><RichTextView html={text} /></Box> : <Said>{text}</Said>;
}

export const paperWaits = (p: Paper) => p.status === 'sent' || p.status === 'opened';
export const onItsWay = (p: Paper) => p.answer !== null && p.answer.refused === null;

/** What became of my answer: on its way to Legal, or why Legal could not take it. */
export function AnswerNote({ paper: { answer } }: Readonly<{ paper: Paper }>) {
  if (!answer) return null;
  return answer.refused
    ? <Alert severity="error">{`Legal could not take your answer: ${answer.refused}`}</Alert>
    : <Alert severity="info">{`You ${answer.action === 'sign' ? 'signed' : 'declined'} it on ${formatDateTime(answer.at)}. Legal confirms it soon.`}</Alert>;
}

type AnswerProps = Readonly<{ paper: PaperText; onDone: () => void }>;

function SignForm({ paper: p, onDone }: AnswerProps) {
  const { org, session } = usePortal();
  const name = p.signerName ?? session.user.name;
  const form = useSchemaForm(signSchema, {
    defaultValues: { agree: false, signedName: '', designation: p.designation ?? '', initials: initials(name) },
    onSubmit: async (values) => {
      await signPaper(org.slug, p.id, { ...values, fingerprint: p.fingerprint });
      notifySuccess('Signed. Legal confirms it soon.');
      onDone();
    },
  });
  return (
    <Form form={form} label="Sign" spacing={1.5}>
      <FormCheckbox name="agree" label="I have read this and agree to sign it electronically" />
      <FormText name="signedName" label="Your full name" required hint="It counts as your signature." autoComplete="name" />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormText name="designation" label="Your designation" required autoComplete="organization-title" />
        <FormText name="initials" label="Your initials" required />
      </Stack>
      <div><FormSubmit busyLabel="Signing…">Sign</FormSubmit></div>
    </Form>
  );
}

function DeclineForm({ paper: p, onDone }: AnswerProps) {
  const { org } = usePortal();
  const form = useSchemaForm(declineSchema, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => {
      await declinePaper(org.slug, p.id, reason);
      notifySuccess('Declined. Legal hears why.');
      onDone();
    },
  });
  return (
    <Form form={form} label="Decline" spacing={1.5}>
      <FormText name="reason" label="Why you do not sign it" required multiline minRows={2} hint="Legal reads this." />
      <div><FormSubmit color="error" busyLabel="Declining…">Decline to sign</FormSubmit></div>
    </Form>
  );
}

/** Sign it, or say why not. */
function Answer(props: AnswerProps) {
  const [declining, setDeclining] = useState(false);
  return (
    <Stack spacing={1.5}>
      <Typography variant="h3" component="h3">{declining ? 'Decline' : 'Sign'}</Typography>
      {declining ? <DeclineForm {...props} /> : <SignForm {...props} />}
      <div><Button color="inherit" onClick={() => setDeclining(!declining)}>{declining ? 'Back to signing' : 'I do not want to sign it'}</Button></div>
    </Stack>
  );
}

/** One paper in a drawer; it looks again by itself until Legal confirmed an answer. */
export function PaperReader({ id, onClose, onDone }: Readonly<{ id: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const state = useApi<PaperText>(paperPath(org.slug, id));
  usePolling(state.reload, { intervalMs: CONFIRM_MS, enabled: state.data !== null && onItsWay(state.data) });
  return (
    <DetailDrawer open onClose={onClose} width="md" title={state.data?.title ?? 'Paper'} subtitle={state.data?.number}>
      <Loaded state={state}>
        {(p) => (
          <Stack spacing={2}>
            <Said label="Message">{p.message}</Said>
            <KeyValues columns={2} items={p.facts} />
            <Wording text={p.content} />
            <Divider />
            {p.signatures.length > 0 && (
              <Stack spacing={1}>
                <Typography variant="h3" component="h3">Who signs it</Typography>
                <KeyValues columns={2} items={p.signatures.map((s) => [[s.name, s.designation].filter(Boolean).join(', '), s.signedAt ? `Signed on ${formatDate(s.signedAt)}` : 'Not yet'])} />
              </Stack>
            )}
            <AnswerNote paper={p} />
            {paperWaits(p) && !onItsWay(p) && <Answer paper={p} onDone={() => { state.reload(); onDone(); }} />}
          </Stack>
        )}
      </Loaded>
    </DetailDrawer>
  );
}
