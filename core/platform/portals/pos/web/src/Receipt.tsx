/** The bill as it prints: the shop, its lines, tax, payments and what the customer gets back. */
import Print from '@mui/icons-material/Print';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import GlobalStyles from '@mui/material/GlobalStyles';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { dateTimeText } from '@dashapp/platform-ui';
import type { Rules } from './api.ts';
import { money } from './common.tsx';

export type ReceiptView = {
  number: string; at: string; lines: Array<{ name: string; qty: number; total: number }>; subtotal: number; discount: number; tax: number; total: number;
  payments: Array<{ type: string; amount: number }>; change: number; customer: string; saved: boolean; rules: Rules;
};

// While printing, only the bill is on paper, 80 mm wide as thermal printers take it.
const PRINT = {
  '@media print': {
    '@page': { size: '80mm auto', margin: 4 },
    'body *': { visibility: 'hidden' },
    '.pos-receipt, .pos-receipt *': { visibility: 'visible' },
    '.pos-receipt': { position: 'absolute', left: 0, top: 0, width: '72mm !important' },
    '.pos-no-print': { display: 'none !important' },
  },
};

const Row = ({ left, right, bold }: Readonly<{ left: string; right: string; bold?: boolean }>) => (
  <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 2, fontWeight: bold ? 700 : 400 }}>
    <span>{left}</span><span>{right}</span>
  </Stack>
);

export function Receipt({ view }: Readonly<{ view: ReceiptView }>) {
  const { rules } = view;
  return (
    <Stack spacing={1}>
      <GlobalStyles styles={PRINT} />
      <Box className="pos-receipt" sx={{ fontFamily: 'monospace', fontSize: 13, p: 1, bgcolor: '#fff', color: '#000' }}>
        <Typography sx={{ fontWeight: 700, textAlign: 'center', color: '#000' }}>{rules.shopName}</Typography>
        {[rules.address, rules.phone, rules.taxNumber].filter(Boolean).map((line) => <Typography key={line} variant="caption" sx={{ display: 'block', textAlign: 'center', color: '#000' }}>{line}</Typography>)}
        <Row left={view.number} right={dateTimeText(new Date(view.at))} />
        {view.customer && <Row left="Customer" right={view.customer} />}
        <hr />
        {view.lines.map((l, i) => <Row key={`${l.name}-${i}`} left={`${l.qty} × ${l.name}`} right={money(l.total)} />)}
        <hr />
        <Row left="Subtotal" right={money(view.subtotal)} />
        {view.discount > 0 && <Row left="Discount" right={`-${money(view.discount)}`} />}
        {view.tax > 0 && <Row left="Tax" right={money(view.tax)} />}
        <Row left="Total" right={money(view.total)} bold />
        {view.payments.map((p, i) => <Row key={`${p.type}-${i}`} left={p.type.toUpperCase()} right={money(p.amount)} />)}
        {view.change > 0 && <Row left="Change" right={money(view.change)} />}
        {rules.receiptFooter && <Typography variant="caption" sx={{ display: 'block', textAlign: 'center', mt: 1, color: '#000' }}>{rules.receiptFooter}</Typography>}
        {view.saved && <Typography variant="caption" sx={{ display: 'block', textAlign: 'center', color: '#000' }}>Saved on this device; it will be sent when the connection is back.</Typography>}
      </Box>
      <Button className="pos-no-print" startIcon={<Print />} onClick={() => window.print()}>Print</Button>
    </Stack>
  );
}
