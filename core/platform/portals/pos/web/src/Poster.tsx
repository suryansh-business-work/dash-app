/** A poster for the wall: the shop's name, a QR code and the link it opens (the public order or booking page). */
import { QrCode, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Rules } from './api.ts';
import { Loaded, Page, useDesk } from './common.tsx';

export function Poster({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const state = useApi<Rules>(desk.url('settings'));
  return (
    <Page title={title} description="Print it and put it where customers wait. The link comes from Settings.">
      <Loaded state={state}>
        {(rules) => rules.orderLink ? (
          <Stack spacing={2} sx={{ alignItems: 'center', textAlign: 'center', p: 4 }} aria-label="Poster">
            <Typography variant="h3">{rules.shopName}</Typography>
            <Typography variant="h5">Scan to order or book</Typography>
            <QrCode text={rules.orderLink} size={280} label={`QR code of ${rules.orderLink}`} />
            <Typography>{rules.orderLink}</Typography>
            <Button variant="contained" onClick={() => window.print()} sx={{ '@media print': { display: 'none' } }}>Print</Button>
          </Stack>
        ) : <Alert severity="info">Set the link of your order or booking page under Settings first.</Alert>}
      </Loaded>
    </Page>
  );
}
