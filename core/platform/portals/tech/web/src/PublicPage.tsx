/**
 * The pages people open without sign-in, all at `/s/<token>`: the status page, the page where somebody asks for their
 * account to be deleted, and the one where a subscriber of the status emails confirms or stops them. The server says
 * which one a token opens.
 */
import { ApiError, ColorModeProvider, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import type { PublicStatus } from './api.ts';
import { Loading } from './common.tsx';
import { PublicDeletion, type DeletionWords } from './PublicDeletion.tsx';
import { StatusMail, StatusVisitor, type MailState } from './PublicStatus.tsx';

/** The token of a public page's address, or null for the portal itself. */
export const pageToken = (pathname: string) => /^\/s\/([\w-]+)\/?$/.exec(pathname)?.[1] ?? null;

type Org = { name: string; logo: string | null };
type Answer = { org: Org } & ({ kind: 'status'; page: PublicStatus } | { kind: 'account-deletion'; page: DeletionWords } | { kind: 'status-mail'; page: MailState });

function Head({ org, title, intro, children }: Readonly<{ org: Org; title: string; intro?: string; children: ReactNode }>) {
  return (
    <Stack spacing={2}>
      <Box>
        {org.logo && <Box component="img" src={org.logo} alt="" sx={{ maxHeight: 48, maxWidth: 200, mb: 1 }} />}
        <Typography variant="subtitle1" component="p">{org.name}</Typography>
        <Typography variant="h1">{title}</Typography>
        {intro && <Typography variant="body2" color="text.secondary" sx={{ mt: 0.5, whiteSpace: 'pre-wrap' }}>{intro}</Typography>}
      </Box>
      {children}
    </Stack>
  );
}

function Visitor({ token }: Readonly<{ token: string }>) {
  const path = `/api/t/${encodeURIComponent(token)}`;
  const { data, error } = useApi<Answer>(path);
  if (!data) {
    if (!error) return <Loading />;
    const gone = error instanceof ApiError && error.status < 500;
    return <Alert severity="info">{gone ? 'There is no page at this address.' : 'This page could not be opened. Please try again in a moment.'}</Alert>;
  }
  const { org } = data;
  if (data.kind === 'account-deletion') return <Head org={org} title={data.page.title} intro={data.page.intro}><PublicDeletion path={path} days={data.page.days} /></Head>;
  if (data.kind === 'status-mail') return <Head org={org} title="Emails about our services"><StatusMail path={path} first={data.page} /></Head>;
  return <Head org={org} title={data.page.title} intro={data.page.intro}><StatusVisitor token={token} path={path} page={data.page} /></Head>;
}

/** A public page with the dashapp theme (light or dark, as the visitor's system prefers). */
export function PublicPage({ token }: Readonly<{ token: string }>) {
  return (
    <ColorModeProvider>
      <Box component="main" sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 6 }, px: 2 }}>
        <Box sx={{ maxWidth: 840, mx: 'auto' }}><Visitor token={token} /></Box>
      </Box>
    </ColorModeProvider>
  );
}
