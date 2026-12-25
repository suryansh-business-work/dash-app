/**
 * The page behind an emailed link (`/s/<token>`): somebody reads a document or contract and signs it, reads a policy
 * and accepts it, or says no and why. The link of a signed copy shows the copy and its PDF.
 */
import { ApiError, Form, formatDate, formatDateTime, FormCheckbox, FormSubmit, FormText, Loading, request, useApi, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import type { SignMethod } from './api.ts';
import { NotOpen, PaperText, PublicShell, type PublicOrg, type PublicPaper } from './publicKit.tsx';
import { acceptSchema, declineSchema, methodOf, signSchema } from './schemas.ts';
import { dataUrl, pictureOf, SignatureFields, signatureStart } from './signature.tsx';

type Asked = {
  paper: PublicPaper; name: string; email: string; designation: string; message: string; from: string;
  status: string; closedAt: string | null; expiresAt: string; methods: SignMethod[];
};
type Opened = { kind: 'sign'; org: PublicOrg; page: Asked } | { kind: 'signed-copy'; org: PublicOrg; page: { paper: PublicPaper } };
type Done = { status: string; closedAt: string | null };

const WHAT: Record<PublicPaper['kind'], string> = { documents: 'document', contracts: 'contract', policies: 'policy' };

function Downloads({ token, paper }: Readonly<{ token: string; paper: PublicPaper }>) {
  const at = `/api/signing/${encodeURIComponent(token)}`;
  return (
    <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', '@media print': { display: 'none' } }}>
      {paper.file && <Button href={`${at}/file`} variant="outlined" color="inherit" sx={{ overflowWrap: 'anywhere' }}>Open the file: {paper.file.name}</Button>}
      <Button href={`${at}/pdf`} variant="outlined" color="inherit">Download PDF</Button>
      <Button color="inherit" onClick={() => window.print()}>Print</Button>
    </Stack>
  );
}

function Signatures({ paper }: Readonly<{ paper: PublicPaper }>) {
  const signed = paper.signatures.filter((s) => s.signedAt);
  if (signed.length === 0) return null;
  return (
    <Box component="section" aria-label="Signed by">
      <Typography variant="h2" sx={{ mb: 1 }}>Signed by</Typography>
      <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
        {signed.map((s) => (
          <Typography component="li" variant="body2" key={`${s.name}-${s.signedAt}`}>
            {[s.name, s.designation, formatDateTime(s.signedAt as string)].filter(Boolean).join(', ')}
          </Typography>
        ))}
      </Box>
    </Box>
  );
}

/** Signs or accepts, or says no. `onStale` reloads the page when its text or its state is no longer the latest. */
function AnswerForm({ token, page, onDone, onStale }: Readonly<{ token: string; page: Asked; onDone: (done: Done) => void; onStale: () => void }>) {
  const policy = page.paper.kind === 'policies';
  const [declining, setDeclining] = useState(false);
  const pad = useRef<HTMLCanvasElement>(null);
  const answer = async (body: object) => {
    try {
      onDone(await request<Done>(`/api/signing/${encodeURIComponent(token)}`, { method: 'POST', body: { fingerprint: page.paper.fingerprint, ...body } }));
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) onStale();
      throw e;
    }
  };
  const decline = useSchemaForm(declineSchema, { defaultValues: { reason: '' }, onSubmit: (values) => answer({ action: 'decline', ...values }) });
  const accept = useSchemaForm(acceptSchema, { defaultValues: { fullName: page.name, agree: false }, onSubmit: (values) => answer({ action: 'sign', ...values }) });
  const sign = useSchemaForm(signSchema(page.methods), {
    defaultValues: { ...signatureStart(page.name, page.designation), agree: false },
    onSubmit: async ({ signature, ...values }) => {
      const method = methodOf(signature, page.methods);
      await answer({ action: 'sign', ...values, method, image: await dataUrl(await pictureOf(signature, method, pad)) });
    },
  });

  const title = policy ? 'Accept this policy' : 'Sign here';
  return (
    <Box sx={{ borderTop: 1, borderColor: 'divider', pt: 2, '@media print': { display: 'none' } }}>
      <Form form={declining ? decline : policy ? accept : sign} label={title}>
        <Typography variant="h2">{declining ? 'Say no' : title}</Typography>
        {declining && <FormText name="reason" label="Why?" multiline minRows={3} hint={`${page.from} gets to read this.`} />}
        {!declining && (
          <>
            {policy ? <FormText name="fullName" label="Your full name" autoComplete="name" /> : <SignatureFields methods={page.methods} pad={pad} />}
            <FormCheckbox name="agree" label={policy ? 'I have read this policy and I accept it.' : 'I have read this and I agree to sign it electronically.'} />
            <Typography variant="caption" color="text.secondary">
              The time, your internet address and your browser are kept with your answer as evidence.
            </Typography>
          </>
        )}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <FormSubmit color={declining ? 'error' : 'primary'} busyLabel="Sending…">{declining ? 'Send my answer' : policy ? 'Accept' : 'Sign'}</FormSubmit>
          <Button color="inherit" onClick={() => setDeclining(!declining)}>{declining ? 'Go back' : 'I do not agree'}</Button>
        </Stack>
      </Form>
    </Box>
  );
}

function closedLine(page: Asked, done: Done): { tone: 'success' | 'info'; text: string } {
  const at = done.closedAt ? ` on ${formatDateTime(done.closedAt)}` : '';
  const what = WHAT[page.paper.kind];
  if (done.status === 'signed') {
    return { tone: 'success', text: `You ${page.paper.kind === 'policies' ? 'accepted' : 'signed'} this ${what}${at}. A confirmation is on its way to ${page.email}.` };
  }
  if (done.status === 'declined') return { tone: 'info', text: `You said no to this ${what}${at}.` };
  return { tone: 'info', text: 'This can no longer be answered. Ask whoever sent it for a new link.' };
}

function ToAnswer({ token, page, onStale }: Readonly<{ token: string; page: Asked; onStale: () => void }>) {
  const [done, setDone] = useState<Done | null>(null);
  const waiting = page.status === 'sent' || page.status === 'opened';
  const over = done ?? (waiting ? null : page);
  const toRead = page.status === 'to-read';
  const closed = over && !toRead && closedLine(page, over);
  return (
    <Stack spacing={3}>
      {closed && <Alert severity={closed.tone}>{closed.text}</Alert>}
      {!closed && (
        <Alert severity="info" icon={false}>
          {toRead ? `${page.from} gives you this ${WHAT[page.paper.kind]} to read. There is nothing to sign.`
            : `${page.from} asks you to ${page.paper.kind === 'policies' ? 'read and accept' : 'read and sign'} this ${WHAT[page.paper.kind]} by ${formatDate(page.expiresAt.slice(0, 10))}.`}
          {page.message && <Box sx={{ mt: 1, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{page.message}</Box>}
        </Alert>
      )}
      <PaperText paper={page.paper}><Downloads token={token} paper={page.paper} /></PaperText>
      <Signatures paper={page.paper} />
      {!closed && !toRead && <AnswerForm token={token} page={page} onDone={setDone} onStale={onStale} />}
    </Stack>
  );
}

export function SignPage({ token }: Readonly<{ token: string }>) {
  const { data, error, reload } = useApi<Opened>(`/api/t/${encodeURIComponent(token)}`);
  return (
    <PublicShell org={data?.org ?? null}>
      {error && <NotOpen error={error} />}
      {!error && !data && <Loading />}
      {!error && data?.kind === 'sign' && <ToAnswer token={token} page={data.page} onStale={reload} />}
      {!error && data?.kind === 'signed-copy' && (
        <Stack spacing={3}>
          <Alert severity="success">A signed copy for you to keep.</Alert>
          <PaperText paper={data.page.paper}><Downloads token={token} paper={data.page.paper} /></PaperText>
          <Signatures paper={data.page.paper} />
        </Stack>
      )}
    </PublicShell>
  );
}
