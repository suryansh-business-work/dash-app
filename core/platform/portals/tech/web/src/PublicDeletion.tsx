/**
 * Where somebody asks for their account to be deleted, or takes that back: they name their email address, type the code
 * that was sent there, and read what happens next. The answer never says whether an address is known before its code.
 */
import { Card, Form, formatDate, FormSubmit, FormText, request, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { RobotTrap } from './common.tsx';
import { askDeletionSchema, codeSchema } from './schemas.ts';

export type DeletionWords = { title: string; intro: string; days: number };
type Sent = { ask: string; minutes: number; email: string };
type Outcome = { state: string; day?: string | null };

const day = (o: Outcome) => (o.day ? ` on ${formatDate(o.day)}` : '');
const SAID: Record<string, (o: Outcome) => string> = {
  asked: (o) => `Your request is in. Your account is deleted${day(o)}. Until then you can change your mind on this page.`,
  waiting: (o) => `You asked for this before. Your account is deleted${day(o)}.`,
  kept: () => 'Your request is taken back. Your account stays.',
  nothing: () => 'No request was waiting, so there was nothing to take back.',
};

export function PublicDeletion({ path, days }: Readonly<{ path: string; days: number }>) {
  const [keep, setKeep] = useState(false);
  const [sent, setSent] = useState<Sent | null>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  if (outcome) return <Alert severity="success">{(SAID[outcome.state] ?? SAID.nothing!)(outcome)}</Alert>;
  if (sent) return <CodeForm path={path} sent={sent} onDone={setOutcome} onBack={() => setSent(null)} />;
  return (
    <>
      <AskForm key={String(keep)} path={path} days={days} keep={keep} onSent={setSent} />
      <Box><Button color="inherit" onClick={() => setKeep(!keep)}>{keep ? 'Delete my account instead' : 'I asked before and want to keep my account'}</Button></Box>
    </>
  );
}

function AskForm({ path, days, keep, onSent }: Readonly<{ path: string; days: number; keep: boolean; onSent: (sent: Sent) => void }>) {
  const form = useSchemaForm(askDeletionSchema, {
    defaultValues: { email: '', name: '', reason: '', website: '' },
    onSubmit: async (asked) => {
      const { ask, minutes } = await request<Sent>(path, { method: 'POST', body: { step: 'ask', ...asked, keep } });
      onSent({ ask, minutes, email: asked.email });
    },
  });
  return (
    <Card title={keep ? 'Keep my account' : 'Delete my account'}>
      <Form form={form}>
        <Typography variant="body2">
          {keep
            ? 'Type the address you asked with. We send a code there, and your request is taken back once you type it.'
            : `Type the address of your account. We send a code there to make sure it is you. ${days === 1 ? 'A day' : `${days} days`} later the account is deleted; until then you can take it back here.`}
        </Typography>
        <FormText name="email" label="Your email" type="email" autoComplete="email" required />
        {!keep && <FormText name="name" label="Your name (optional)" autoComplete="name" />}
        {!keep && <FormText name="reason" label="Why are you leaving? (optional)" multiline minRows={2} />}
        <RobotTrap form={form} />
        <FormSubmit busyLabel="Sending…" sx={{ alignSelf: 'flex-start' }}>Send me a code</FormSubmit>
      </Form>
    </Card>
  );
}

function CodeForm({ path, sent, onDone, onBack }: Readonly<{ path: string; sent: Sent; onDone: (outcome: Outcome) => void; onBack: () => void }>) {
  const form = useSchemaForm(codeSchema, {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => onDone(await request<Outcome>(path, { method: 'POST', body: { step: 'confirm', ask: sent.ask, code } })),
  });
  return (
    <Card title="Type the code">
      <Form form={form}>
        <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>We sent a code to {sent.email}. It works for {sent.minutes} minutes. Look in the spam folder too.</Typography>
        <FormText name="code" label="Code" required autoComplete="one-time-code" slotProps={{ htmlInput: { inputMode: 'numeric', maxLength: 12 } }} sx={{ maxWidth: 240 }} />
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          <FormSubmit busyLabel="Checking…">Confirm</FormSubmit>
          <Button color="inherit" onClick={onBack}>Use another address</Button>
        </Stack>
      </Form>
    </Card>
  );
}
