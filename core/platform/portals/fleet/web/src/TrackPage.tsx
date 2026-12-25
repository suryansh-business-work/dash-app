/** The page behind a delivery's link (`/t/<organization>/<code>`), without sign-in: how it stands, who brings it, where they are, and stars at the end. */
import { ApiError, Card, clock, ColorModeProvider, Form, FormSubmit, FormText, Loading, request, rules, StatusChip, useApi, usePolling, useSchemaForm, y, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Rating from '@mui/material/Rating';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Track } from './api.ts';
import { Plan, type Point } from './Plan.tsx';

type At = { org: string; code: string };
/** The organization and code of the page's address. */
export function trackOf(path: string): At | null {
  const found = /^\/t\/([\w-]+)\/(\w+)\/?$/.exec(path);
  return found && { org: found[1]!, code: found[2]! };
}

const STATUS: Readonly<Record<string, [string, Tone]>> = {
  new: ['Looking for a rider', 'info'], offered: ['Looking for a rider', 'info'], assigned: ['The rider picks it up', 'info'], 'picked-up': ['On its way', 'info'], delivered: ['Delivered', 'good'], failed: ['Not delivered', 'bad'], cancelled: ['Cancelled', 'bad'],
};

/** The rider and the door, when both are known. */
export function places(t: Track): Point[] {
  const { rider, to } = t;
  const at = (id: string, label: string, kind: Point['kind'], p: { lat?: number | null; lng?: number | null } | null | undefined): Point[] => (p?.lat != null && p.lng != null ? [{ id, label, kind, lat: p.lat, lng: p.lng }] : []);
  return [...at('to', 'You', 'drop', to), ...at('rider', rider?.name ?? '', 'rider', rider)];
}

const schema = y.object({ note: rules.text(1000) });

function Rate({ path, reload }: Readonly<{ path: string; reload: () => void }>) {
  const [stars, setStars] = useState<number | null>(null);
  const form = useSchemaForm(schema, {
    defaultValues: { note: '' },
    onSubmit: async (v) => { await request(`${path}/rate`, { method: 'POST', body: { ...v, rating: stars } }); reload(); },
  });
  return (
    <Card title="How was it?">
      <Form form={form} label="How was it?">
        <Rating size="large" value={stars} onChange={(_, value) => setStars(value)} />
        <FormText name="note" label="Anything to add?" multiline />
        <Box><FormSubmit disabled={!stars}>Send</FormSubmit></Box>
      </Form>
    </Card>
  );
}

function Shown({ t, path, reload }: Readonly<{ t: Track; path: string; reload: () => void }>) {
  const [label, tone] = STATUS[t.status]!;
  const where = places(t);
  return (
    <Stack spacing={2}>
      <Box><Typography variant="h1">{label}</Typography><Typography color="text.secondary">Delivery {t.number}</Typography></Box>
      <Stack direction="row" spacing={1}>
        {t.minutes ? <StatusChip label={`About ${t.minutes} minutes`} tone={tone} /> : null}
        {t.dueAt && !t.closedAt && <StatusChip label={`Planned for ${clock(t.dueAt)}`} />}
        {t.closedAt && <StatusChip label={clock(t.closedAt)} tone={tone} />}
      </Stack>
      {t.rider && (
        <Card title={t.rider.name} action={<Button variant="outlined" href={`tel:${t.rider.phone}`}>Call</Button>}>
          <Typography>{t.rider.rating > 0 ? `${t.rider.rating} of 5 stars` : 'Your rider'}</Typography>
          {t.status === 'picked-up' && t.drops > 1 && <Typography color="text.secondary">{t.left} deliveries are left on this round.</Typography>}
        </Card>
      )}
      {where.length > 0 && <Plan label="Where the rider is" points={where} />}
      {t.status === 'delivered' && (t.rated ? <Alert severity="success">Thank you for your answer.</Alert> : <Rate path={path} reload={reload} />)}
    </Stack>
  );
}

function Opened({ at }: Readonly<{ at: At }>) {
  const path = `/api/public/fleet/${at.org}/track/${at.code}`;
  const state = useApi<Track>(path);
  usePolling(state.reload, { intervalMs: 10_000 });
  if (state.data) return <Shown t={state.data} path={path} reload={state.reload} />;
  if (!state.error) return <Loading />;
  const gone = state.error instanceof ApiError && state.error.status === 404;
  return <Alert severity="info">{gone ? 'This delivery was not found. Please check the link.' : 'The page could not be opened. Please try again in a moment.'}</Alert>;
}

export const TrackPage = ({ at }: Readonly<{ at: At }>) => (
  <ColorModeProvider>
    <Box component="main" sx={{ minHeight: '100vh', maxWidth: 640, mx: 'auto', bgcolor: 'background.default', py: { xs: 2, sm: 4 }, px: 2 }}><Opened at={at} /></Box>
  </ColorModeProvider>
);
