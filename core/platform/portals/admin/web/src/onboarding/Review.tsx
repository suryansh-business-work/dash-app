/** One request: what they sent, what was said, the checks before a yes, and the answer. */
import { errorMessage, Form, FormRadio, formatDateTime, FormSelect, FormSubmit, FormText, KeyValues, notifyError, notifySuccess, useApi, usePortal, useSchemaForm, useWatch } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useState, type ReactNode } from 'react';
import { Loading, Problem } from '../common.tsx';
import { act, casePath, type Act, type Review } from './api.ts';
import { answerSchema, noteSchema } from './schemas.ts';
import { KINDS, Status } from './status.tsx';

const DONE = ['approved', 'declined', 'withdrawn'];
const DID: Record<string, string> = {
  sent: 'Sent it', wrote: 'Wrote again', withdrew: 'Took it back', take: 'Looks after it', check: 'Ticked', uncheck: 'Unticked', note: 'Changed the note',
  ask: 'Asked', reply: 'Answered', close: 'Closed it', approve: 'Approved', decline: 'Declined',
};

export function ReviewDialog({ id, onClose, onOpen }: Readonly<{ id: string; onClose: () => void; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const small = useMediaQuery('(max-width:600px)');
  const { data, error, reload } = useApi<Review>(casePath(org.slug, id));
  const [newer, setNewer] = useState<Review | null>(null);
  const one = newer?.id === id ? newer : data?.id === id ? data : null;
  const send = async (body: Omit<Act, 'version'>) => setNewer(await act(org.slug, id, { ...body, version: one!.version }));
  return (
    <Dialog open onClose={onClose} maxWidth="md" fullWidth fullScreen={small} aria-labelledby="review-title">
      <DialogTitle id="review-title" sx={{ overflowWrap: 'anywhere' }}>{one ? `${one.number} ${one.title}` : 'Request'}</DialogTitle>
      <DialogContent dividers>
        {!one ? (error ? <Problem error={error} retry={reload} /> : <Loading />) : <Body key={one.id} one={one} send={send} onOpen={onOpen} />}
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

type Shared = Readonly<{ one: Review; send: (body: Omit<Act, 'version'>) => Promise<void> }>;
const Part = ({ title, children }: Readonly<{ title: string; children: ReactNode }>) => (
  <Stack component="section" spacing={1} aria-label={title}><Typography variant="h2">{title}</Typography>{children}</Stack>
);

function Body({ one, send, onOpen }: Shared & { onOpen: (id: string) => void }) {
  const decided = DONE.includes(one.status);
  const now = (body: Omit<Act, 'version'>) => void send(body).catch((e: unknown) => notifyError(errorMessage(e)));
  const about = one.aboutLabel || one.about;
  return (
    <Stack spacing={3}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <Status of={one.status} />
        <Typography variant="body2" color="text.secondary">{KINDS[one.kind]} · sent {formatDateTime(one.createdAt)} · {one.owner ? `looked after by ${one.owner}` : 'nobody looks after it yet'}</Typography>
        {!decided && !one.mine && !one.owner && <Button variant="outlined" color="inherit" onClick={() => now({ action: 'take' })}>Look after it</Button>}
      </Stack>
      {one.mine && <Alert severity="info">This is your own request. Someone else has to answer it.</Alert>}
      <Part title="What they sent">
        <KeyValues items={[['Name', one.name], ['Company', one.company], ['Email', one.email], ['Phone', one.phone], ['About', about], ...one.answers.map((a): [string, string] => [a.label, a.value])]} />
        {one.files.map((f) => <Link key={f.id} href={one.filesAt + encodeURIComponent(f.id)} target="_blank" rel="noopener" sx={{ py: 1, overflowWrap: 'anywhere' }}>{f.name}</Link>)}
        {one.consentText && <Typography variant="caption" color="text.secondary">Agreed {formatDateTime(one.consentAt)}: “{one.consentText}”</Typography>}
      </Part>
      {one.checklist.length > 0 && (
        <Part title="Checks before a yes">
          {one.checklist.map((c) => (
            <FormControlLabel
              key={c.key} disabled={decided || one.mine} label={`${c.label}${c.required ? '' : ' (optional)'}${c.by ? ` · ${c.by}` : ''}`}
              control={<Checkbox checked={Boolean(c.by)} onChange={(e) => now({ action: 'check', key: c.key, done: e.target.checked })} />}
            />
          ))}
        </Part>
      )}
      {one.thread.length > 0 && (
        <Part title="Messages">
          {one.thread.map((l) => (
            <Box key={l.at + l.from} sx={{ p: 1.5, border: 1, borderColor: 'divider', borderRadius: 1 }}>
              <Typography variant="caption" color="text.secondary">{l.by} · {formatDateTime(l.at)}</Typography>
              <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{l.text}</Typography>
            </Box>
          ))}
        </Part>
      )}
      {!decided && !one.mine && <Answer one={one} send={send} />}
      {!one.mine && <Note one={one} send={send} />}
      {one.before.length > 0 && (
        <Part title="Also from this person">
          {one.before.map((b) => <Button key={b.id} color="inherit" onClick={() => onOpen(b.id)} sx={{ alignSelf: 'flex-start', gap: 1 }}>{b.number} {b.title} <Status of={b.status} /></Button>)}
        </Part>
      )}
      <Part title="History">
        <Box component="ol" sx={{ m: 0, pl: 2.5 }}>
          {one.history.map((h) => (
            <Typography component="li" variant="body2" key={h.at + h.did} sx={{ overflowWrap: 'anywhere' }}>{formatDateTime(h.at)} · {h.by || one.email} · {DID[h.did]}{h.text && `: ${h.text}`}</Typography>
          ))}
        </Box>
      </Part>
    </Stack>
  );
}

function Answer({ one, send }: Shared) {
  const support = one.kind === 'support';
  const form = useSchemaForm(answerSchema, {
    defaultValues: { action: '', text: '', partner: '' },
    onSubmit: async (v) => {
      await send({ action: v.action, text: v.text, ...(v.action === 'approve' && v.partner && { partner: v.partner }) });
      notifySuccess('Saved. The person gets an email.');
      form.reset();
    },
  });
  const action = useWatch({ control: form.control, name: 'action' }) as string;
  const joins = one.kind === 'application' && action === 'approve';
  return (
    <Part title="Your answer">
      <Form form={form} label="Your answer">
        <FormRadio
          name="action" label="What do you want to do?" row options={[
            { value: 'ask', label: 'Ask them something' }, { value: 'reply', label: 'Write to them' },
            ...(support ? [{ value: 'close', label: 'Close it' }] : [{ value: 'approve', label: 'Approve' }, { value: 'decline', label: 'Decline' }]),
          ]}
        />
        {joins && one.matches.length > 0 && (
          <FormSelect name="partner" label="Partner" none="A new partner" options={one.matches.map((m) => ({ value: m.id, label: `Add to ${m.name}` }))} hint="There is a partner with this name or address already." />
        )}
        {joins && <Typography variant="body2" color="text.secondary">They become an active partner. If partners may sign in, they can with {one.email}.</Typography>}
        <FormText name="text" label={action === 'decline' ? 'Reason' : 'Message'} hint="The person reads this." multiline minRows={3} />
        <FormSubmit busyLabel="Saving…" sx={{ alignSelf: 'flex-start' }}>Save and tell them</FormSubmit>
      </Form>
    </Part>
  );
}

function Note({ one, send }: Shared) {
  const form = useSchemaForm(noteSchema, { defaultValues: { text: one.note }, onSubmit: async (v) => { await send({ action: 'note', text: v.text }); form.reset(v); } });
  return (
    <Part title="Note for the team">
      <Form form={form} label="Note for the team">
        <FormText name="text" label="Note" hint="The person never sees it." multiline />
        <FormSubmit variant="outlined" sx={{ alignSelf: 'flex-start' }}>Save the note</FormSubmit>
      </Form>
    </Part>
  );
}
