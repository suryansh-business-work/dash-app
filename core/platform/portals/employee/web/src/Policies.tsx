/** Policies and papers: what I have to read and accept, and the papers Legal sent me to read and sign. */
import {
  Card, DetailDrawer, Form, formatDate, formatDateTime, FormCheckbox, FormSubmit, FormText, KeyValues, notifySuccess, SectionHeader, StatusChip, useApi, useParam, usePolling, usePortal,
  useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Empty, Loaded, Said, Status } from './common.tsx';
import { acceptPolicy, policiesPath, policyPath, type Paper, type Papers, type Policy, type PolicyText } from './desk.ts';
import { AnswerNote, CONFIRM_MS, onItsWay, PaperReader, paperWaits, Wording } from './PaperReader.tsx';
import { acceptSchema } from './peopleSchemas.ts';

const day = (v: string | null) => v && formatDate(v);
/** Given only to read, until it is taken back. */
const TO_READ = 'to-read';
const PAPERS: Record<string, string> = { policy: 'Policy', document: 'Document', contract: 'Contract' };
/** "acceptable-use" as "Acceptable use": the category's own name is Legal's. */
const words = (v: string | null) => v && `${v.slice(0, 1).toUpperCase()}${v.slice(1).replaceAll('-', ' ')}`;

function AcceptForm({ policy, onDone }: Readonly<{ policy: PolicyText; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(acceptSchema, {
    defaultValues: { read: false, signedName: '' },
    onSubmit: async ({ signedName }) => {
      await acceptPolicy(org.slug, policy.id, { contentHash: policy.contentHash, signedName });
      notifySuccess('Accepted. Thank you.');
      onDone();
    },
  });
  return (
    <Form form={form} label="Accept" spacing={1.5}>
      <FormCheckbox name="read" label="I have read it and I accept it" />
      <FormText name="signedName" label="Your full name" required hint="It counts as your signature." autoComplete="name" />
      <div><FormSubmit busyLabel="Signing…">Accept and sign</FormSubmit></div>
    </Form>
  );
}

function Reader({ id, onClose, onDone }: Readonly<{ id: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const state = useApi<PolicyText>(policyPath(org.slug, id));
  const p = state.data;
  return (
    <DetailDrawer open onClose={onClose} width="md" title={p?.title ?? 'Policy'} subtitle={p?.effectiveDate && `Valid from ${formatDate(p.effectiveDate)}`}>
      <Loaded state={state}>
        {(policy) => (
          <Stack spacing={2}>
            {policy.changed && <Alert severity="info">The wording changed since you accepted it.</Alert>}
            <Wording text={policy.content} />
            {policy.acceptedAt
              ? <Alert severity="success">{`You accepted it on ${formatDateTime(policy.acceptedAt)}${policy.signedName ? ` as ${policy.signedName}` : ''}.`}</Alert>
              : <AcceptForm policy={policy} onDone={() => { state.reload(); onDone(); }} />}
          </Stack>
        )}
      </Loaded>
    </DetailDrawer>
  );
}

/** How I stand to a policy; nothing for one that I may read and need not accept. */
function Standing({ policy: p }: Readonly<{ policy: Policy }>) {
  if (p.waits) return <StatusChip label={p.changed ? 'Changed, accept again' : 'To accept'} tone="warn" />;
  return p.acceptedAt && <StatusChip label="Accepted" tone="good" />;
}

function PolicyCard({ policy: p, onOpen }: Readonly<{ policy: Policy; onOpen: () => void }>) {
  return (
    <Card title={p.title} action={<Standing policy={p} />}>
      <Stack spacing={1.5}>
        <KeyValues columns={3} items={[
          ['Category', words(p.category)], ['Valid from', day(p.effectiveDate)], p.waits ? ['Accept until', day(p.answerBy)] : ['Accepted on', day(p.acceptedAt)],
        ]} />
        <Said label="Message">{p.message}</Said>
        <div><Button size="small" color="inherit" variant={p.waits ? 'contained' : 'outlined'} onClick={onOpen}>{p.waits ? 'Read and accept' : 'Read'}</Button></div>
      </Stack>
    </Card>
  );
}

/** One whose wording Legal keeps in a file, or may not be signed by name, opens with the link in Legal's email only. */
function PaperCard({ paper: p, onOpen }: Readonly<{ paper: Paper; onOpen: () => void }>) {
  const waits = paperWaits(p);
  const toRead = p.status === TO_READ;
  const sign = waits && !onItsWay(p);
  return (
    <Card title={p.title} action={<Status value={p.status} />}>
      <Stack spacing={1.5}>
        <KeyValues columns={3} items={[['Kind', PAPERS[p.kind]], ['Sent', day(p.sentAt)], waits ? ['Answer until', day(p.answerBy)] : ['Closed', day(p.closedAt)]]} />
        <Said label="Message">{p.message}</Said>
        <AnswerNote paper={p} />
        {p.here && <div><Button size="small" color="inherit" variant={sign ? 'contained' : 'outlined'} onClick={onOpen}>{sign ? 'Read and sign' : 'Read'}</Button></div>}
        {toRead && !p.here && <Typography variant="body2" color="text.secondary">Read it with your personal link in the email from Legal.</Typography>}
        {waits && !p.here && <Typography variant="body2" color="text.secondary">Sign it with your personal link in the email from Legal.</Typography>}
      </Stack>
    </Card>
  );
}

export function Policies({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const state = useApi<Papers>(policiesPath(org.slug));
  const [open, setOpen] = useParam('policy');
  const [paper, setPaper] = useParam('paper');
  usePolling(state.reload, { intervalMs: CONFIRM_MS, enabled: state.data?.papers.some(onItsWay) ?? false });
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The rules everyone here accepts, and the papers that need your signature." />
      <Loaded state={state}>
        {({ policies, papers }) => {
          const waiting = policies.filter((p) => p.waits).length;
          const toRead = papers.filter((p) => p.status === TO_READ);
          const toSign = papers.filter((p) => p.status !== TO_READ);
          const card = (p: Paper) => <PaperCard key={p.id} paper={p} onOpen={() => setPaper(p.id)} />;
          return (
            <Stack spacing={2}>
              {waiting > 0 && <Alert severity="warning">{`${waiting} ${waiting === 1 ? 'policy waits' : 'policies wait'} for you. Read it, then accept it with your name.`}</Alert>}
              <Typography variant="h2" component="h2">Policies</Typography>
              {policies.length === 0 && <Empty>No policies yet.</Empty>}
              {policies.map((p) => <PolicyCard key={p.id} policy={p} onOpen={() => setOpen(p.id)} />)}
              <Typography variant="h2" component="h2">Papers to sign</Typography>
              {toSign.length === 0 && <Empty>Nothing to sign.</Empty>}
              {toSign.map(card)}
              {toRead.length > 0 && <Typography variant="h2" component="h2">Papers to read</Typography>}
              {toRead.map(card)}
            </Stack>
          );
        }}
      </Loaded>
      {open && <Reader key={open} id={open} onClose={() => setOpen(null)} onDone={state.reload} />}
      {paper && <PaperReader key={paper} id={paper} onClose={() => setPaper(null)} onDone={state.reload} />}
    </Stack>
  );
}
