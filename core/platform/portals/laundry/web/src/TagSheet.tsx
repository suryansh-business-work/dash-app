/** The tags of an order's pieces, one label each (50 × 25 mm), on screen and on the label printer. */
import { dateTimeText, QrCode, type PortalRecord } from '@dashapp/platform-ui';
import Print from '@mui/icons-material/Print';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import GlobalStyles from '@mui/material/GlobalStyles';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ItemValues, OrderValues, Rec } from './api.ts';
import { useRecords } from './common.tsx';

export type Label = { tag: string; number: string; garment: string; code: string; express: boolean; due: string };

// While printing, only the labels are on paper, one per page of the label roll.
const PRINT = {
  '@media print': {
    '@page': { size: '50mm 25mm', margin: 0 },
    'body *': { visibility: 'hidden' },
    '.laundry-tags, .laundry-tags *': { visibility: 'visible' },
    '.laundry-tags': { position: 'absolute', left: 0, top: 0, display: 'block !important' },
    '.laundry-tag': { width: '50mm !important', height: '25mm !important', margin: '0 !important', border: 'none !important', breakAfter: 'page', padding: '1.5mm !important' },
    '.laundry-tag svg': { width: '20mm !important' },
    '.laundry-no-print': { display: 'none !important' },
  },
};

/** The garments and services the labels name: names by id, and the codes of services. */
export function useCatalogue() {
  const garments = useRecords('garments').items;
  const services = useRecords('services').items;
  const fabrics = useRecords('fabrics').items;
  const of = (all: PortalRecord[], id: string | undefined, key = 'name') => String(all.find((r) => r.id === id)?.values[key] ?? '');
  return {
    garments, services, fabrics,
    garment: (id: string | undefined) => of(garments, id),
    service: (id: string | undefined) => of(services, id),
    code: (id: string | undefined) => of(services, id, 'code').toUpperCase(),
  };
}

/** The label of each piece of an order. */
export function labelsOf(order: Rec<OrderValues>, items: Rec<ItemValues>[], cat: ReturnType<typeof useCatalogue>): Label[] {
  const due = order.values.dueAt ? dateTimeText(new Date(order.values.dueAt)) : '';
  return items.map((i) => ({ tag: i.values.tag, number: order.values.number, garment: cat.garment(i.values.garment), code: cat.code(i.values.service), express: i.values.express, due }));
}

function Tag({ label }: Readonly<{ label: Label }>) {
  return (
    <Stack
      component="li" className="laundry-tag" direction="row"
      sx={{ width: 240, height: 120, p: 1, gap: 1, alignItems: 'center', border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: '#fff', color: '#000', overflow: 'hidden', breakInside: 'avoid' }}
    >
      <QrCode text={label.tag} size={88} label={`QR code of tag ${label.tag}`} />
      <Box sx={{ minWidth: 0, lineHeight: 1.2 }}>
        <Typography sx={{ fontFamily: 'monospace', fontWeight: 700, fontSize: 15, color: '#000' }}>{label.tag}</Typography>
        <Typography sx={{ fontSize: 12, color: '#000' }}>Order {label.number}</Typography>
        <Typography noWrap sx={{ fontSize: 12, color: '#000' }}>{[label.garment, label.code].filter(Boolean).join(' · ')}</Typography>
        {label.express && <Typography sx={{ fontSize: 12, fontWeight: 700, color: '#000' }}>EXPRESS</Typography>}
        {label.due && <Typography sx={{ fontSize: 11, color: '#000' }}>Due {label.due}</Typography>}
      </Box>
    </Stack>
  );
}

/** The labels, and the button that prints them. */
export function TagSheet({ labels }: Readonly<{ labels: Label[] }>) {
  return (
    <Stack spacing={2}>
      <GlobalStyles styles={PRINT} />
      <Box className="laundry-no-print">
        <Button variant="contained" color="inherit" startIcon={<Print />} onClick={() => window.print()}>Print tags</Button>
      </Box>
      <Box component="ul" className="laundry-tags" aria-label="Tags to print" sx={{ listStyle: 'none', m: 0, p: 0, display: 'flex', flexWrap: 'wrap', gap: 1 }}>
        {labels.map((l) => <Tag key={l.tag} label={l} />)}
      </Box>
    </Stack>
  );
}
