/** One document of one person: what they sent, the decision, and everything that happened to it. */
import { Form, formatDate, formatDateTime, FormRadio, FormSubmit, FormText, KeyValues, notifySuccess, RevealNumber, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useState } from 'react';
import { Loading, Problem } from '../common.tsx';
import { decide, fullNumber, paperPath, type Kind, type One } from './api.ts';
import { PaperFiles } from './Files.tsx';
import { SendDialog } from './Mine.tsx';
import { decideSchema } from './schemas.ts';
import { PaperStatus, WHAT } from './words.tsx';

export function PaperDialog({ id, kinds, onClose }: Readonly<{ id: string; kinds: Kind[]; onClose: () => void }>) {
  const { org } = usePortal();
  const small = useMediaQuery('(max-width:600px)');
  const { data, error, reload } = useApi<One>(paperPath(org.slug, id));
  return (
    <Dialog open onClose={onClose} maxWidth="md" fullWidth fullScreen={small} aria-labelledby="paper-title">
      <DialogTitle id="paper-title" sx={{ overflowWrap: 'anywhere' }}>{data ? `${data.label} of ${data.name || data.person}` : 'Document'}</DialogTitle>
      <DialogContent dividers>
        {data ? <Body one={data} kind={kinds.find((k) => k.key === data.kind && k.on)} reload={reload} /> : error ? <Problem error={error} retry={reload} /> : <Loading />}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

const day = (value: string) => (value ? formatDate(value) : '—');

function Body({ one, kind, reload }: Readonly<{ one: One; kind?: Kind; reload: () => void }>) {
  const { org } = usePortal();
  const [adding, setAdding] = useState(false);
  const reveal = async () => {
    const number = await fullNumber(org.slug, one.id);
    reload();
    return number;
  };
  return (
    <Stack spacing={3}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <PaperStatus of={one} />
        <Typography variant="body2" color="text.secondary">{one.sentAt ? `Sent ${formatDateTime(one.sentAt)} by ${one.sentBy}` : 'Nothing of it is kept now'}</Typography>
      </Stack>
      <KeyValues
        items={[
          ['Person', one.person],
          ['Number', one.full ? <RevealNumber key="number" masked={one.number} reveal={reveal} /> : one.number || '—'],
          ['Name on it', one.nameOn || '—'],
          ['Ends', day(one.expiresOn)],
          ['Needed by', day(one.dueOn)],
        ]}
      />
      {one.sameName === false && <Alert severity="warning">The name on the document is not the name in their profile ({one.name}).</Alert>}
      {one.reason && <Typography>{one.reviewedBy}: {one.reason}</Typography>}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <PaperFiles paper={one} onOpened={reload} />
        {one.canReview && one.canSend && one.status !== 'sent' && kind && <Button variant="outlined" color="inherit" onClick={() => setAdding(true)}>Add it for them</Button>}
      </Stack>
      {!one.canReview && <Alert severity="info">This is your own document. Another owner or admin decides about it.</Alert>}
      {one.canReview && one.sentAt && <Decision key={one.version} one={one} onDone={reload} />}
      <Stack component="section" spacing={1} aria-label="History">
        <Typography variant="h2">History</Typography>
        <Box component="ol" sx={{ m: 0, pl: 2.5 }}>
          {one.history.map((l) => <Typography component="li" variant="body2" key={l.id} sx={{ overflowWrap: 'anywhere' }}>{formatDateTime(l.at)} · {l.by} · {WHAT[l.what]}{l.text && `: ${l.text}`}</Typography>)}
        </Box>
      </Stack>
      {adding && <SendDialog kind={kind!} person={one.person} onClose={() => setAdding(false)} onSent={() => { setAdding(false); reload(); }} />}
    </Stack>
  );
}

function Decision({ one, onDone }: Readonly<{ one: One; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(decideSchema, {
    defaultValues: { action: '', text: '' },
    onSubmit: async (v) => {
      await decide(org.slug, one.id, { ...v, version: one.version });
      notifySuccess('Saved. The person gets an email.');
      onDone();
    },
  });
  const decides = one.status === 'sent' ? [{ value: 'approve', label: 'Approve' }, { value: 'reject', label: 'Reject' }] : [];
  const again = one.status === 'again' ? [] : [{ value: 'again', label: 'Ask for it again' }];
  return (
    <Form form={form} label="Your decision">
      <FormRadio name="action" label="What do you want to do?" row options={[...decides, ...again, { value: 'erase', label: 'Erase the number and files' }]} />
      <FormText name="text" label="Reason" hint="The person reads this." multiline minRows={2} />
      <FormSubmit busyLabel="Saving…" sx={{ alignSelf: 'flex-start' }}>Save and tell them</FormSubmit>
    </Form>
  );
}
