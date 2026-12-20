/** `/waitlist/<organization>`, open to anyone: leave an address for a place that is not open yet, or for a city. */
import { ApiError, Card, ColorModeProvider, Form, formatDate, FormRadio, FormSubmit, FormText, Loading, Problem, useApi, useSchemaForm, useWatch } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { join, publicPath, type Open } from './api.ts';
import { ELSEWHERE, joinSchema } from './schemas.ts';

export function WaitlistPage({ org }: Readonly<{ org: string }>) {
  const { data, error, reload } = useApi<Open>(publicPath(org));
  const gone = error instanceof ApiError && error.status === 404;
  return (
    <ColorModeProvider>
      <Box component="main" sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 6 }, px: 2, '& .MuiButton-root': { minHeight: 44 } }}>
        <Stack spacing={2} sx={{ maxWidth: 640, mx: 'auto' }}>
          {data ? <JoinForm org={org} open={data} /> : gone ? <Alert severity="info">There is no page at this address.</Alert> : error ? <Problem error={error} retry={reload} /> : <Loading />}
        </Stack>
      </Box>
    </ColorModeProvider>
  );
}

function JoinForm({ org, open }: Readonly<{ org: string; open: Open }>) {
  const [done, setDone] = useState('');
  const form = useSchemaForm(joinSchema, {
    defaultValues: { place: open.places.length > 0 ? '' : ELSEWHERE, city: '', email: '', name: '', website: '' },
    onSubmit: async ({ place, ...v }) => {
      await join(org, { ...v, place: place === ELSEWHERE ? '' : place });
      setDone(v.email);
    },
  });
  const place = useWatch({ control: form.control, name: 'place' }) as string;
  const chosen = open.places.find((p) => p.id === place);
  return (
    <>
      <Box>
        <Typography variant="subtitle1" component="p">{open.org}</Typography>
        <Typography variant="h1" sx={{ overflowWrap: 'anywhere' }}>Be the first to know</Typography>
        <Typography variant="body2" color="text.secondary">We write to you once, when we open where you are.</Typography>
      </Box>
      {done ? (
        <Alert severity="success" action={<Button color="inherit" onClick={() => { form.reset(); setDone(''); }}>Add another place</Button>}>Thank you. We write to {done} when we open.</Alert>
      ) : (
        <Card title="Where are you?">
          <Form form={form}>
            {open.places.length > 0 && (
              <FormRadio
                name="place" label="Place" required
                options={[...open.places.map((p) => ({ value: p.id, label: [p.name, p.city !== p.name && p.city, p.date && `opens ${formatDate(p.date)}`].filter(Boolean).join(' · ') })), { value: ELSEWHERE, label: 'Somewhere else' }]}
              />
            )}
            {chosen?.note && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{chosen.note}</Typography>}
            {place === ELSEWHERE && <FormText name="city" label="Your city" required autoComplete="address-level2" />}
            <FormText name="email" label="Your email" type="email" required autoComplete="email" />
            <FormText name="name" label="Your name" autoComplete="name" />
            <Box aria-hidden sx={{ position: 'absolute', left: -9999 }}><input {...form.register('website')} tabIndex={-1} autoComplete="off" /></Box>
            <Typography variant="caption" color="text.secondary">{open.org} keeps your address for this one email. Every email has a link to stop them.</Typography>
            <FormSubmit busyLabel="Sending…" sx={{ alignSelf: 'flex-start' }}>Tell me when you open</FormSubmit>
          </Form>
        </Card>
      )}
    </>
  );
}
