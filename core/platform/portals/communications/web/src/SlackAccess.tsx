/** Which Slack workspace is connected, what the bot may not do there yet and how to let it, and reading it again. */
import { errorMessage, formatDateTime, notifySuccess, notifyWarning, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { count } from './common.tsx';
import { syncWorkspace, workspacePath, type Permission, type Workspace } from './slackApi.ts';

function Missing({ permissions }: Readonly<{ permissions: Permission[] }>) {
  if (permissions.length === 0) return null;
  const needed = permissions.some((p) => p.needed);
  return (
    <Alert severity={needed ? 'error' : 'info'}>
      <Typography variant="body2">{needed ? 'The bot cannot post yet.' : 'The bot may not do everything yet.'} Missing permissions:</Typography>
      <Stack component="ul" sx={{ my: 0.5, pl: 2.5 }}>
        {permissions.map((p) => <li key={p.scope}><Typography variant="body2" component="span"><code>{p.scope}</code>: {p.what}</Typography></li>)}
      </Stack>
      <Typography variant="body2">
        Add them at <Link href="https://api.slack.com/apps" target="_blank" rel="noopener noreferrer">api.slack.com/apps</Link>: your app → OAuth &amp; Permissions → Bot Token Scopes.
        Install the app in the workspace again, then press Refresh from Slack.
      </Typography>
    </Alert>
  );
}

export function SlackAccess({ onSynced }: Readonly<{ onSynced: () => void }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Workspace>(workspacePath(org.slug));
  const [busy, setBusy] = useState(false);
  const refresh = async () => {
    setBusy(true);
    try {
      const done = await syncWorkspace(org.slug);
      if (done.skipped.length) notifyWarning(`Not listed, because another channel here has the name: ${done.skipped.join(', ')}.`);
      else notifySuccess(`${count(done.channels)} channels read from Slack.`);
      onSynced();
    } catch (e) {
      notifyWarning(errorMessage(e));
    }
    setBusy(false);
    reload();
  };
  const trouble = error ? errorMessage(error) : data?.error;
  return (
    <Paper variant="outlined" sx={{ p: 1.5 }}>
      <Stack spacing={1}>
        <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
          <Typography variant="body2" sx={{ flexGrow: 1, overflowWrap: 'anywhere' }}>
            {data?.team ? `${data.team}, as ${data.bot}. Read ${formatDateTime(data.readAt!)}.` : 'The channels were not read from Slack yet.'}
          </Typography>
          <Button variant="outlined" onClick={() => void refresh()} disabled={busy}>{busy ? 'Reading…' : 'Refresh from Slack'}</Button>
        </Stack>
        {trouble && <Alert severity="error">{trouble}</Alert>}
        {data?.more && <Alert severity="info">The workspace has more than 1,000 channels; only the first were read.</Alert>}
        <Missing permissions={(data?.permissions ?? []).filter((p) => !p.granted)} />
      </Stack>
    </Paper>
  );
}
