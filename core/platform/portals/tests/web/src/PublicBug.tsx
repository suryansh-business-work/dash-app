/** One bug behind a link (`/s/<token>`), for somebody without an account: what is broken, how to see it, and how far it is. */
import { ApiError, Card, ColorModeProvider, formatDate, KeyValues, Loading, StatusChip, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Container from '@mui/material/Container';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { SharedBug } from './api.ts';
import { Plain, Severity } from './common.tsx';

/** The token a path opens, or null for the portal itself. */
export const bugToken = (path: string): string | null => /^\/s\/([\w-]+)\/?$/.exec(path)?.[1] ?? null;

function why(error: Error): string {
  if (!(error instanceof ApiError) || error.status === 429 || error.status >= 500) return 'The bug could not be read. Please try again in a moment.';
  return 'This link does not work any more. Ask the person who sent it for a new one.';
}

function Shown({ org, page }: Readonly<SharedBug>) {
  return (
    <Stack spacing={2}>
      <div>
        <Typography variant="body2" color="text.secondary">{[org.name, page.project].filter(Boolean).join(' · ')}</Typography>
        <Typography variant="h1" sx={{ overflowWrap: 'anywhere' }}>{page.title}</Typography>
        <Stack direction="row" sx={{ gap: 0.75, mt: 1 }}>
          <StatusChip label={page.statusLabel} tone={['fixed', 'closed'].includes(page.status) ? 'good' : 'info'} />
          <Severity value={page.severity} label={page.severityLabel} />
        </Stack>
      </div>
      {page.description && <Card title="What happens"><Plain>{page.description}</Plain></Card>}
      {page.steps.length > 0 && (
        <Card title="Steps to see it">
          <ol style={{ margin: 0, paddingInlineStart: 20 }}>{page.steps.map((step, i) => <li key={i}>{step}</li>)}</ol>
        </Card>
      )}
      <Card title="Details">
        <KeyValues items={[
          ['Due', page.dueDate && formatDate(page.dueDate)], ['Environment', page.environment], ['Version', page.build], ['Times seen', String(page.occurrences)],
          ['Reported', formatDate(page.createdAt)], ['Last changed', formatDate(page.updatedAt)],
        ]} />
      </Card>
    </Stack>
  );
}

function Bug({ token }: Readonly<{ token: string }>) {
  const { data, error } = useApi<SharedBug>(`/api/t/${encodeURIComponent(token)}`);
  if (error) return <Alert severity="info">{why(error)}</Alert>;
  return data ? <Shown {...data} /> : <Loading />;
}

export function PublicBug({ token }: Readonly<{ token: string }>) {
  return <ColorModeProvider><Container component="main" maxWidth="md" sx={{ py: 4 }}><Bug token={token} /></Container></ColorModeProvider>;
}
