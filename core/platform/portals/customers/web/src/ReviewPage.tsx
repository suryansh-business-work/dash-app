/**
 * What a review link or its QR code opens (`/r/<organization>/<code>`), without sign-in. Every guest gets the same way to
 * Google, whatever stars they choose: Google forbids asking only the happy ones. Few stars only open the private form too.
 */
import { ApiError, Card, ColorModeProvider, Form, FormSubmit, FormText, Loading, request, useApi, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Rating from '@mui/material/Rating';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import type { ReviewAsk } from './api.ts';
import { words } from './CustomerActions.tsx';

export type At = { org: string; code: string };
/** The review link an address opens, or null for the portal itself. */
export function linkOf(pathname: string): At | null {
  const found = /^\/r\/([a-z0-9-]+)\/([A-Za-z0-9]{10})\/?$/.exec(pathname);
  return found && { org: found[1]!, code: found[2]! };
}

const LOW = 3;
const base = ({ org, code }: At) => `/api/public/customers/${org}/reviews/${code}`;
/** Counts what a guest did. A guest never hears when that fails. */
const count = (at: At, what: 'scans' | 'stars' | 'google') => void request(`${base(at)}/count`, { method: 'POST', body: { what } }).catch(() => undefined);

export const privateSchema = y.object({ text: words(2000).required('Tell us what happened.'), name: words(100).default(''), contact: words(200).default('') });

function Private({ at, stars, onSent }: Readonly<{ at: At; stars: number | null; onSent: () => void }>) {
  const form = useSchemaForm(privateSchema, {
    defaultValues: { text: '', name: '', contact: '' },
    onSubmit: async (v) => { await request(`${base(at)}/private`, { method: 'POST', body: { ...v, stars } }); onSent(); },
  });
  return (
    <Card title="Tell us privately">
      <Form form={form} label="Tell us privately">
        <Typography variant="body2" color="text.secondary">Only the team reads this. It is not a public review.</Typography>
        <FormText name="text" label="What happened?" required multiline minRows={4} />
        <FormText name="name" label="Your name" />
        <FormText name="contact" label="Phone or email" hint="If you want an answer." />
        <Box><FormSubmit busyLabel="Sending…">Send</FormSubmit></Box>
      </Form>
    </Card>
  );
}

function Ask({ at, page }: Readonly<{ at: At; page: ReviewAsk }>) {
  const [stars, setStars] = useState<number | null>(null);
  const [telling, setTelling] = useState(false);
  const [sent, setSent] = useState(false);
  useEffect(() => {
    const seen = `review-link-${at.code}`;
    if (sessionStorage.getItem(seen)) return;
    sessionStorage.setItem(seen, '1');
    count(at, 'scans');
  }, [at]);
  const choose = (n: number | null) => {
    if (stars === null) count(at, 'stars');
    setStars(n);
    if (n !== null && n <= LOW) setTelling(true);
  };
  return (
    <Stack spacing={3}>
      <Box sx={{ textAlign: 'center' }}>
        <Typography variant="h1">{page.place}</Typography>
        <Typography color="text.secondary">{[page.business, page.city].filter((s) => s && s !== page.place).join(', ')}</Typography>
      </Box>
      <Stack spacing={1} sx={{ alignItems: 'center' }}>
        <Typography variant="h2" component="h2">How was it?</Typography>
        <Rating name="stars" size="large" value={stars} onChange={(_, n) => choose(n)} getLabelText={(n) => `${n} of 5`} sx={{ fontSize: '3rem' }} />
        {stars !== null && <Typography role="status">Thank you.</Typography>}
      </Stack>
      <Stack spacing={1.5} sx={{ alignItems: 'center' }}>
        {page.google && (
          <>
            <Typography>Your review on Google helps others, good or bad.</Typography>
            <Button variant="contained" size="large" href={page.google} target="_blank" rel="noopener" onClick={() => count(at, 'google')}>Write a review on Google</Button>
          </>
        )}
        {!telling && <Button color="inherit" onClick={() => setTelling(true)}>Tell us privately</Button>}
      </Stack>
      {sent && <Alert severity="success">Thank you. The team has your message.</Alert>}
      {telling && !sent && <Private at={at} stars={stars} onSent={() => setSent(true)} />}
    </Stack>
  );
}

function Opened({ at }: Readonly<{ at: At }>) {
  const state = useApi<ReviewAsk>(base(at));
  if (state.data) return <Ask at={at} page={state.data} />;
  if (!state.error) return <Loading />;
  const gone = state.error instanceof ApiError && state.error.status === 404;
  return <Alert severity="info">{gone ? 'This link is no longer in use.' : 'The page could not be opened. Please try again in a moment.'}</Alert>;
}

export const ReviewPage = ({ at }: Readonly<{ at: At }>) => (
  <ColorModeProvider>
    <Box component="main" sx={{ minHeight: '100vh', maxWidth: 560, mx: 'auto', bgcolor: 'background.default', py: { xs: 3, sm: 6 }, px: 2 }}><Opened at={at} /></Box>
  </ColorModeProvider>
);
