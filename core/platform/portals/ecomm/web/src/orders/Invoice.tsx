/** An order as a page to print or keep as PDF: the invoice, or the packing slip without prices. */
import { formatDate, formatMoney, ScrollBox } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { num, text, type Address, type Figures, type Order, type OrderLine } from '../api.ts';
import { AddressText } from '../common.tsx';
import { PrintDialog } from '../print/PrintDialog.tsx';
import { Totals, type Money } from './Totals.tsx';

function Party({ label, address, name }: Readonly<{ label: string; address: Address; name: string }>) {
  return (
    <Box sx={{ flex: 1, minWidth: 0 }}>
      <Typography variant="caption" color="text.secondary">{label}</Typography>
      <AddressText value={{ ...address, name: address.name || name }} />
    </Box>
  );
}

function Lines({ lines, prices, money }: Readonly<{ lines: readonly OrderLine[]; prices: boolean; money: Money }>) {
  const codes = prices && lines.some((l) => l.taxCode);
  return (
    <ScrollBox label="Products">
      <Table size="small" aria-label="Products">
        <TableHead>
          <TableRow>
            <TableCell>Product</TableCell>
            {codes && <TableCell>Tax code</TableCell>}
            <TableCell align="right">Pieces</TableCell>
            {prices && <><TableCell align="right">Price</TableCell><TableCell align="right">Tax</TableCell><TableCell align="right">Amount</TableCell></>}
          </TableRow>
        </TableHead>
        <TableBody>
          {lines.map((l) => (
            <TableRow key={l.variant}>
              <TableCell>{l.title}<Typography variant="caption" color="text.secondary" component="div">{l.sku}</Typography></TableCell>
              {codes && <TableCell>{l.taxCode}</TableCell>}
              <TableCell align="right">{l.quantity}</TableCell>
              {prices && <><TableCell align="right">{money(l.price)}</TableCell><TableCell align="right">{l.taxRate}%</TableCell><TableCell align="right">{money(l.gross)}</TableCell></>}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

export type SheetKind = 'invoice' | 'slip';
const TITLES: Record<SheetKind, string> = { invoice: 'Invoice', slip: 'Packing slip' };

export const shopName = ({ shop }: Pick<Order, 'shop'>): string => shop.legalName || shop.shopName || 'Your shop';

/** What a sheet shows of an order. The customer's own copy has no more than this. */
export type Printed = Pick<Order, 'lines' | 'delivery' | 'billing' | 'shop'> & Omit<Figures, 'pointsEarned' | 'shippingTax' | 'tax'> & { record: Pick<Order['record'], 'createdAt' | 'values'> };

/** One order on one sheet. */
export function Sheet({ order, kind, money = (amount) => formatMoney(amount) }: Readonly<{ order: Printed; kind: SheetKind; money?: Money }>) {
  const { record, shop } = order;
  const prices = kind === 'invoice';
  const contact = [shop.address, shop.email, shop.phone, shop.website, shop.taxNumber && `Tax number: ${shop.taxNumber}`].filter(Boolean).join('\n');
  return (
    <Stack className="print-sheet" component="article" aria-label={`${TITLES[kind]} ${text(record, 'number')}`} spacing={2}>
      <Stack direction="row" spacing={2} sx={{ justifyContent: 'space-between' }}>
        <Box sx={{ minWidth: 0 }}>
          <Typography variant="h2">{shopName(order)}</Typography>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{contact}</Typography>
        </Box>
        <Box sx={{ textAlign: 'right', flexShrink: 0 }}>
          <Typography variant="h2">{TITLES[kind]}</Typography>
          <Typography variant="body2">{text(record, 'number')}</Typography>
          <Typography variant="body2">{formatDate(record.createdAt.slice(0, 10))}</Typography>
        </Box>
      </Stack>
      <Stack direction="row" spacing={2}>
        <Party label="Deliver to" address={order.delivery} name={text(record, 'customerName')} />
        {prices && <Party label="Bill to" address={order.billing ?? order.delivery} name={text(record, 'customerName')} />}
      </Stack>
      <Lines lines={order.lines} prices={prices} money={money} />
      {prices && (
        <Box sx={{ alignSelf: 'flex-end', width: '100%', maxWidth: 300 }}>
          <Totals of={order} money={money} paid={num(record, 'paid')} refunded={num(record, 'refunded')} due={num(record, 'due')} />
        </Box>
      )}
      {text(record, 'note') && <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>Note: {text(record, 'note')}</Typography>}
      {prices && shop.invoiceNote && <Typography variant="body2" color="text.secondary" sx={{ whiteSpace: 'pre-line' }}>{shop.invoiceNote}</Typography>}
    </Stack>
  );
}

export function Invoice({ order, kind, onClose }: Readonly<{ order: Order; kind: SheetKind; onClose: () => void }>) {
  return <PrintDialog title={TITLES[kind]} onClose={onClose}><Sheet order={order} kind={kind} /></PrintDialog>;
}
