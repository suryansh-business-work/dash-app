/**
 * Content checks: the automatic check of listing text before it is published (a phone number, an email address, a link,
 * a way to pay outside the platform, a word that is not allowed). Apps ask it with a key; here the team tries a text and
 * reads what the check warned about.
 */
import { FormDialog, FormText, LogView, StatusChip, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, type ContentCheck } from './api.ts';
import { useModule } from './common.tsx';
import { contentCheckSchema } from './schemas.ts';

const KINDS: Record<string, string> = { phone: 'Phone number', email: 'Email address', link: 'Link', payment: 'Payment', word: 'Word', ai: 'AI' };
const AI_SAYS: Record<string, string> = {
  clear: 'The AI read it too and found nothing.',
  concern: 'The AI read it too and found a problem.',
};

function Result({ result }: Readonly<{ result: ContentCheck }>) {
  return (
    <Stack spacing={1} aria-label="Result of the check">
      {result.ok
        ? <Alert severity="success">Nothing found. This text can be published.</Alert>
        : <Alert severity="warning">The check found {result.flags.length} {result.flags.length === 1 ? 'thing' : 'things'} to warn about.</Alert>}
      {result.flags.map((f) => (
        <Stack key={`${f.kind}-${f.found}`} direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
          <StatusChip label={KINDS[f.kind] ?? f.kind} tone="warn" />
          {f.found && <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{f.found}</Typography>}
          <Typography variant="body2" color="text.secondary">{f.message}</Typography>
        </Stack>
      ))}
      {AI_SAYS[result.ai.state] && <Typography variant="body2" color="text.secondary">{AI_SAYS[result.ai.state]}</Typography>}
      {result.ai.state === 'unavailable' && <Typography variant="body2" color="text.secondary">The AI could not read it: {result.ai.error}</Typography>}
    </Stack>
  );
}

export function TryText({ onClose, onChecked }: Readonly<{ onClose: () => void; onChecked: () => void }>) {
  const { org } = usePortal();
  const [result, setResult] = useState<ContentCheck | null>(null);
  const form = useSchemaForm(contentCheckSchema, {
    defaultValues: { subject: '', text: '' },
    onSubmit: async (v) => {
      setResult(await api.checkContent(org.slug, v));
      onChecked();
    },
  });
  return (
    <FormDialog title="Check a text" submitLabel="Check the text" maxWidth="md" onClose={onClose} form={form}>
      <FormText name="subject" label="What it belongs to" hint="A listing's name or number, to find the check again. Optional." />
      <FormText name="text" label="The text to check" multiline minRows={5} />
      {result && <Result result={result} />}
    </FormDialog>
  );
}

export function ContentChecks({ title }: Readonly<{ title: string }>) {
  const module = useModule('content-checks');
  const [trying, setTrying] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      <Typography variant="body2" color="text.secondary">
        Your apps ask for this check before they publish a listing, with a key (Legal settings). A text the check warned about is kept here.
      </Typography>
      <LogView
        module={module}
        filters={['origin', 'ai']}
        columns={['subject', 'flagCount', 'origin', 'ai', 'excerpt']}
        reloadKey={reloadKey}
        empty="Nothing was warned about yet."
        actions={<Button variant="contained" color="inherit" onClick={() => setTrying(true)}>Check a text</Button>}
      />
      {trying && <TryText onClose={() => setTrying(false)} onChecked={() => setReloadKey((k) => k + 1)} />}
    </Stack>
  );
}
