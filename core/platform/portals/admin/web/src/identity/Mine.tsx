/** The documents the organization asks of the person who is signed in, and the form to send one. */
import { Card, errorMessage, FormDate, FormDialog, formatDate, FormText, notifyError, notifySuccess, useApi, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, Problem } from '../common.tsx';
import { decide, minePath, sendPaper, type Kind, type Mine as MineAnswer, type Paper } from './api.ts';
import { FormPapers, PaperFiles, type Picked } from './Files.tsx';
import { sendSchema } from './schemas.ts';
import { PaperStatus } from './words.tsx';

export function Mine() {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { data, error, reload } = useApi<MineAnswer>(minePath(org.slug));
  const [sending, setSending] = useState<Kind | null>(null);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const takeBack = async (p: Paper) => {
    if (!(await confirm({ title: 'Take it back?', message: `The number and files of “${p.label}” are erased.`, confirmLabel: 'Take it back', destructive: true }))) return;
    try {
      await decide(org.slug, p.id, { action: 'withdraw', version: p.version });
      notifySuccess('Taken back.');
    } catch (failure) {
      notifyError(errorMessage(failure));
    }
    reload();
  };
  return (
    <Stack spacing={2}>
      {data.intro && <Typography sx={{ whiteSpace: 'pre-wrap' }}>{data.intro}</Typography>}
      {!data.ready && <Alert severity="warning">Documents cannot be sent yet: this server has no key to seal them with. Ask the DashApp team.</Alert>}
      {data.left === 0 && <Alert severity="info">You sent {data.perDay} documents in a day, which is the most. You can send more tomorrow.</Alert>}
      <Typography variant="body2" color="text.secondary">Only you and the owners and admins of {org.name} can open what you send. Every time somebody does is written down.</Typography>
      {data.items.length === 0 && <Empty>Your organization asks for no documents.</Empty>}
      {data.items.map(({ kind, document: p }) => (
        <Card key={kind.key} title={kind.label}>
          <Stack spacing={1}>
            {kind.hint && <Typography variant="body2">{kind.hint}</Typography>}
            {p && <Where of={p} />}
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
              {data.ready && data.left > 0 && kind.on && (p?.canSend ?? true) && (
                <Button variant="contained" aria-label={`${p?.sentAt ? 'Send another' : 'Send it'}: ${kind.label}`} onClick={() => setSending(kind)}>{p?.sentAt ? 'Send another' : 'Send it'}</Button>
              )}
              {p && <PaperFiles paper={p} />}
              {p?.status === 'sent' && <Button color="inherit" onClick={() => void takeBack(p)}>Take it back</Button>}
            </Stack>
          </Stack>
        </Card>
      ))}
      {sending && <SendDialog kind={sending} onClose={() => setSending(null)} onSent={() => { setSending(null); reload(); }} />}
    </Stack>
  );
}

/** Where a document of the person stands. */
function Where({ of: p }: Readonly<{ of: Paper }>) {
  const waits = ['asked', 'again'].includes(p.status);
  return (
    <>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}><PaperStatus of={p} />{p.number && <span>{p.number}</span>}</Stack>
      {p.note && waits && <Typography variant="body2">{p.askedBy}: {p.note}</Typography>}
      {p.reason && <Alert severity={p.status === 'approved' ? 'success' : 'warning'}>{p.reason}</Alert>}
      {p.dueOn && waits && <Typography variant="body2">Needed by {formatDate(p.dueOn)}</Typography>}
      {p.expiresOn && <Typography variant="body2">{p.expired ? 'Ended' : 'Ends'} {formatDate(p.expiresOn)}</Typography>}
    </>
  );
}

/** Sends a document of the caller, or of `person` when the team adds one for somebody. */
export function SendDialog({ kind, person = '', onClose, onSent }: Readonly<{ kind: Kind; person?: string; onClose: () => void; onSent: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(sendSchema(kind), {
    defaultValues: { person, number: '', nameOn: '', expiresOn: '', files: [] as Picked[] },
    onSubmit: async ({ files, ...v }) => {
      await sendPaper(org.slug, { ...v, kind: kind.key, files: files.map((f) => f.key) });
      notifySuccess('Sent. It is checked by a person.');
      onSent();
    },
  });
  const kept = kind.number === 'last' ? 'Only its last characters are kept.' : 'It is kept sealed.';
  return (
    <FormDialog title={kind.label} description={person ? `For ${person}` : kind.hint} form={form} submitLabel="Send" busyLabel="Sending…" onClose={onClose}>
      <FormText name="nameOn" label="Name on the document" required autoComplete="off" />
      {kind.number !== 'none' && <FormText name="number" label="Number" required autoComplete="off" hint={kind.format ? `Like ${kind.format}. ${kept}` : kept} />}
      {kind.expires && <FormDate name="expiresOn" label="Ends on" required />}
      <FormPapers />
    </FormDialog>
  );
}
