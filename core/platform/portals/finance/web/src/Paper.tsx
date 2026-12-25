/** A document on screen: an invoice, receipt or payment statement, the same words and amounts as its PDF. */
import { formatDate, formatMoney, ScrollBox } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import type { PaperData } from './billing.ts';

function Who({ label, party }: Readonly<{ label: string; party: PaperData['from'] }>) {
  const lines = [party.address, party.email, party.phone, party.taxNumber && `${party.taxLabel} ${party.taxNumber}`].filter(Boolean);
  return (
    <Box sx={{ flex: 1, minWidth: 180 }}>
      <Typography variant="caption" color="text.secondary">{label}</Typography>
      <Typography variant="subtitle2">{party.name}</Typography>
      {lines.map((l) => <Typography key={l} variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{l}</Typography>)}
    </Box>
  );
}

export function PaperView({ paper: p, logo }: Readonly<{ paper: PaperData; logo?: string | null }>) {
  // The document's own currency: a customer opens it without an organization around it.
  const money = (n: number) => formatMoney(n, p.currency);
  const facts = [['Issued', p.issueDate && formatDate(p.issueDate)], ['Due', p.dueDate && formatDate(p.dueDate)], ['Reference', p.reference], ['Place of supply', p.placeOfSupply]].filter(([, v]) => v);
  const sums: Array<[string, string]> = [
    ['Subtotal', money(p.subtotal)],
    ...(p.discount ? [['Discount', `−${money(p.discount)}`] as [string, string]] : []),
    ...p.taxes.map((x): [string, string] => [`${x.name} ${x.pct}%${p.inclusive ? ' (included)' : ''}`, money(x.amount)]),
    ...(p.roundOff ? [['Round-off', money(p.roundOff)] as [string, string]] : []),
    ['Total', money(p.total)],
    ...(p.paid ? ([['Paid', money(p.paid)], ['Balance due', money(p.balance)]] as Array<[string, string]>) : []),
  ];
  const texts = [['How to pay', p.payInstructions], ['Notes', p.notes], ['Terms', p.terms]].filter(([, v]) => v);
  return (
    <Stack component="article" spacing={2} aria-label={`${p.heading} ${p.number}`}>
      <Stack direction="row" spacing={2} sx={{ alignItems: 'flex-start' }}>
        <Box sx={{ flexGrow: 1 }}>
          <Typography variant="h5" component="h2">{p.heading}</Typography>
          <Typography>{p.number}</Typography>
        </Box>
        {logo && <Box component="img" src={logo} alt={p.from.name} sx={{ maxHeight: 56, maxWidth: 160 }} />}
      </Stack>
      {facts.length > 0 && (
        <Stack direction="row" useFlexGap sx={{ flexWrap: 'wrap', columnGap: 3 }}>
          {facts.map(([label, value]) => <Typography key={label} variant="body2">{label}: <b>{value}</b></Typography>)}
        </Stack>
      )}
      <Stack direction="row" useFlexGap spacing={2} sx={{ flexWrap: 'wrap' }}><Who label="From" party={p.from} /><Who label="To" party={p.to} /></Stack>
      <ScrollBox label="Lines">
        <Table size="small" aria-label="Lines">
          <TableHead><TableRow><TableCell>Item</TableCell><TableCell align="right">Quantity</TableCell><TableCell align="right">Price</TableCell><TableCell align="right">Amount</TableCell></TableRow></TableHead>
          <TableBody>
            {p.lines.map((l, i) => (
              <TableRow key={i}>
                <TableCell>{l.description}{l.discountPct ? <Typography variant="caption" component="div" color="text.secondary">{l.discountPct}% off</Typography> : null}{l.hsn && <Typography variant="caption" component="div" color="text.secondary">HSN/SAC {l.hsn}</Typography>}</TableCell>
                <TableCell align="right">{[l.quantity, l.unit].filter(Boolean).join(' ')}</TableCell>
                <TableCell align="right">{money(l.unitPrice)}</TableCell>
                <TableCell align="right">{money(l.amount)}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </ScrollBox>
      <Box component="dl" aria-label="Totals" sx={{ m: 0, ml: 'auto !important', minWidth: 240 }}>
        {sums.map(([label, value]) => (
          <Stack key={label} direction="row" sx={{ justifyContent: 'space-between', gap: 3, fontWeight: label === 'Total' || label === 'Balance due' ? 700 : 400 }}>
            <Box component="dt">{label}</Box><Box component="dd" sx={{ m: 0 }}>{value}</Box>
          </Stack>
        ))}
      </Box>
      {p.paymentUrl && <Link href={p.paymentUrl} target="_blank" rel="noreferrer">Pay online</Link>}
      {texts.map(([label, value]) => (
        <Box key={label}>
          <Typography variant="subtitle2">{label}</Typography>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{value}</Typography>
        </Box>
      ))}
      {p.footer && <Typography variant="caption" color="text.secondary">{p.footer}</Typography>}
    </Stack>
  );
}
