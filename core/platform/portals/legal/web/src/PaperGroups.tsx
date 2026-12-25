/** Groups of papers: contracts, policies and documents that somebody gets together, and handing a whole group to a person. */
import {
  Card, FormAutocomplete, FormDialog, FormText, notifySuccess, sectionPath, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { api, type GroupPaper, type HandedOver, type PaperGroup, type PaperGroups as Answer } from './api.ts';
import { Confirm, Empty, Loading, Problem, Row, useManager } from './common.tsx';
import { groupSchema, handSchema } from './schemas.ts';

const KIND: Record<GroupPaper['kind'], string> = { document: 'Document', contract: 'Contract', policy: 'Policy' };

type DialogProps = Readonly<{ onClose: () => void; onDone: () => void }>;

function GroupDialog({ group, papers, onClose, onDone }: DialogProps & Readonly<{ group: PaperGroup | null; papers: GroupPaper[] }>) {
  const { org } = usePortal();
  const form = useSchemaForm(groupSchema, {
    defaultValues: { name: group?.name ?? '', description: group?.description ?? '', papers: (group?.papers ?? []).map((p) => p.id) },
    onSubmit: async (values) => {
      await api.saveGroup(org.slug, group, values);
      notifySuccess('Saved.');
      onDone();
    },
  });
  return (
    <FormDialog title={group ? `Change “${group.name}”` : 'New group of papers'} submitLabel="Save" busyLabel="Saving…" form={form} onClose={onClose}>
      <FormText name="name" label="Name" placeholder="Joining papers" required />
      <FormText name="description" label="What it is for" multiline minRows={2} />
      <FormAutocomplete name="papers" label="Papers" multiple required options={papers.map((p) => ({ value: p.id, label: `${p.title} (${KIND[p.kind]})` }))} />
    </FormDialog>
  );
}

function HandDialog({ group, onClose, onDone }: Readonly<{ group: PaperGroup; onClose: () => void; onDone: (result: HandedOver) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(handSchema, {
    defaultValues: { name: '', email: '', designation: '', message: '' },
    onSubmit: async ({ message, ...person }) => onDone(await api.handGroup(org.slug, group.id, { person, message })),
  });
  return (
    <FormDialog title={`Hand “${group.name}” to somebody`} description="They get an email for each paper, with a link of their own to read and sign or accept it." submitLabel="Send" busyLabel="Sending…" form={form} onClose={onClose}>
      <Row>
        <FormText name="name" label="Name" required />
        <FormText name="email" label="Email" type="email" required />
      </Row>
      <FormText name="designation" label="Signs as" placeholder="Designer" />
      <FormText name="message" label="Message" multiline minRows={2} hint="A few words for the emails (optional)." />
    </FormDialog>
  );
}

function Result({ result, onClose }: Readonly<{ result: HandedOver; onClose: () => void }>) {
  return (
    <Alert severity={result.left.length > 0 ? 'warning' : 'success'} onClose={onClose}>
      {result.asked.length > 0 ? `Sent: ${result.asked.join(', ')}.` : 'Nothing was sent.'}
      {result.left.map((l) => <div key={l.title}>{`${l.title}: ${l.why}`}</div>)}
    </Alert>
  );
}

type Open = { what: 'edit'; group: PaperGroup | null } | { what: 'hand' | 'delete'; group: PaperGroup };

export function PaperGroups({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const state = useApi<Answer>(api.groups(org.slug));
  const [open, setOpen] = useState<Open | null>(null);
  const [result, setResult] = useState<HandedOver | null>(null);
  const close = () => setOpen(null);
  const done = () => {
    close();
    state.reload();
  };
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
        <Typography variant="h1">{title}</Typography>
        {manager && state.data && <Button variant="contained" onClick={() => setOpen({ what: 'edit', group: null })}>New group</Button>}
      </Stack>
      <Typography color="text.secondary">Papers that somebody gets together, such as the joining papers. HR can hand the same groups to employees.</Typography>
      {result && <Result result={result} onClose={() => setResult(null)} />}
      {state.error && <Problem error={state.error} retry={state.reload} />}
      {!state.data && !state.error && <Loading />}
      {state.data?.groups.length === 0 && <Empty>No groups yet.</Empty>}
      {state.data?.groups.map((g) => (
        <Card key={g.id} title={g.name}>
          <Stack spacing={1}>
            {g.description && <Typography variant="body2" color="text.secondary">{g.description}</Typography>}
            {g.papers.length === 0 && <Typography variant="body2">None of its papers is in use any more.</Typography>}
            {g.papers.map((p) => (
              <Typography key={p.id} variant="body2" sx={{ overflowWrap: 'anywhere' }}>
                <Link component={RouterLink} to={`${sectionPath(org.slug, p.module)}?open=${encodeURIComponent(p.id)}`}>{p.title}</Link>{` · ${KIND[p.kind]}`}
              </Typography>
            ))}
            {manager && (
              <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
                <Button size="small" variant="outlined" color="inherit" disabled={g.papers.length === 0} aria-label={`Hand over: ${g.name}`} onClick={() => setOpen({ what: 'hand', group: g })}>Hand over</Button>
                <Button size="small" color="inherit" aria-label={`Change: ${g.name}`} onClick={() => setOpen({ what: 'edit', group: g })}>Change</Button>
                <Button size="small" color="error" aria-label={`Delete: ${g.name}`} onClick={() => setOpen({ what: 'delete', group: g })}>Delete</Button>
              </Stack>
            )}
          </Stack>
        </Card>
      ))}
      {open?.what === 'edit' && <GroupDialog group={open.group} papers={state.data!.papers} onClose={close} onDone={done} />}
      {open?.what === 'hand' && <HandDialog group={open.group} onClose={close} onDone={(r) => { close(); setResult(r); }} />}
      {open?.what === 'delete' && (
        <Confirm title={`Delete “${open.group.name}”?`} confirmLabel="Delete" danger onClose={close} onConfirm={async () => { await api.deleteGroup(org.slug, open.group.id); done(); }}>
          The papers stay, and who was asked to sign them can still do so.
        </Confirm>
      )}
    </Stack>
  );
}
