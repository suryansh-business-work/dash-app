/** Look up a public profile on a network: what its public pages say, with the pages it was read from. */
import { formatDateTime, FormCheckbox, FormDialog, FormSelect, FormText, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, NETWORKS } from '../common.tsx';
import { lookupSchema } from '../schemas.ts';
import { lookUp, type Looked } from './api.ts';

export function Result({ looked }: Readonly<{ looked: Looked }>) {
  if (looked.status === 'not-found') return <Typography role="status">{looked.message}</Typography>;
  const { profile } = looked;
  const facts = [profile.followers && `${profile.followers} followers`, profile.website].filter(Boolean).join(' · ');
  return (
    <Stack spacing={1.5} role="region" aria-label="What was found">
      <Typography variant="h3" component="h3">{profile.name || `@${looked.username}`}</Typography>
      {profile.bio && <Typography variant="body2">{profile.bio}</Typography>}
      {facts && <Typography variant="body2" color="text.secondary">{facts}</Typography>}
      {profile.topics.length > 0 && (
        <Stack direction="row" sx={{ gap: 0.75, flexWrap: 'wrap' }}>{profile.topics.map((t) => <Chip key={t} label={t} size="small" />)}</Stack>
      )}
      {looked.findings.map((f) => (
        <Stack key={f.signal} spacing={0.25}>
          <Typography variant="subtitle2" component="h4">{f.signal}</Typography>
          <Typography variant="body2">{f.summary}</Typography>
          {f.sourceUrls.map((u) => <Link key={u} variant="caption" href={u} target="_blank" rel="noopener noreferrer">{u}</Link>)}
        </Stack>
      ))}
      <Typography variant="caption" color="text.secondary">
        {looked.fromCache ? 'Looked up earlier, ' : 'Looked up now, '}{formatDateTime(looked.fetchedAt)}. {looked.note}
      </Typography>
      <Stack component="ul" sx={{ m: 0, pl: 2.5 }} aria-label="Pages read">
        {looked.sources.map((s) => (
          <li key={s.url}><Link variant="caption" href={s.url} target="_blank" rel="noopener noreferrer">{s.title || s.url}</Link></li>
        ))}
      </Stack>
    </Stack>
  );
}

export function LookupDialog({ onClose }: Readonly<{ onClose: () => void }>) {
  const { org } = usePortal();
  const [looked, setLooked] = useState<Looked | null>(null);
  const form = useSchemaForm(lookupSchema, {
    defaultValues: { network: 'instagram', username: '', place: '', refresh: false },
    onSubmit: async (values) => setLooked(await lookUp(org.slug, values)),
  });
  return (
    <FormDialog
      title="Look up a public profile"
      description="Reads the public web pages that talk about a profile. It needs a web search connected in the Integrations portal."
      submitLabel="Look up"
      busyLabel="Looking…"
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      <FormSelect name="network" label="Network" options={choices(NETWORKS)} />
      <FormText name="username" label="Handle or link" hint="For example @bluecafe, or the address of the profile" />
      <FormText name="place" label="City or area" hint="Optional. Helps when many profiles share a name" />
      <FormCheckbox name="refresh" label="Search again, even if it was looked up in the last day" />
      {looked && <Result looked={looked} />}
    </FormDialog>
  );
}
