/** The QR code of every table on one print, each with the shop's name and the table's, to cut and stick. */
import { QrCode, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import type { Stickers as All } from './api.ts';
import { Loaded, Page, useDesk } from './common.tsx';

export function Stickers({ onClose }: Readonly<{ onClose: () => void }>) {
  const state = useApi<All>(useDesk().url('tables/qr'));
  return (
    <Page
      title="QR codes of the tables" description="Print them, cut them out and put one on each table."
      actions={<Box sx={{ '@media print': { display: 'none' } }}><Button onClick={onClose}>Back to the floor</Button><Button variant="contained" onClick={() => window.print()}>Print</Button></Box>}
    >
      <Loaded state={state}>
        {({ shop, tables, missing }) => (
          <>
            {missing.length > 0 && <Alert severity="info" sx={{ '@media print': { display: 'none' } }}>{`No code yet for ${missing.join(', ')}. An owner or admin makes them by opening this page.`}</Alert>}
            {tables.length === 0 && <Alert severity="info">Add a table to the floor first.</Alert>}
            <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(220px, 1fr))' }}>
              {tables.map((t) => (
                <Box key={t.url} sx={{ display: 'grid', justifyItems: 'center', gap: 1, p: 2, border: 1, borderColor: 'divider', borderRadius: 1, breakInside: 'avoid' }}>
                  <Typography sx={{ fontWeight: 700 }}>{shop}</Typography>
                  <QrCode text={t.url} size={180} label={`QR code of ${t.table}`} />
                  <Typography variant="h6">{t.table}</Typography>
                  <Typography variant="body2">Scan to see the menu and order</Typography>
                </Box>
              ))}
            </Box>
          </>
        )}
      </Loaded>
    </Page>
  );
}
