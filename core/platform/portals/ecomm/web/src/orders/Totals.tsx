/** The sum at the foot of an order, a quote and an invoice. */
import { formatMoney } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { Figures } from '../api.ts';

function Sum({ label, value, strong }: Readonly<{ label: string; value: string; strong?: boolean }>) {
  const sx = strong ? { fontWeight: 700 } : undefined;
  return (
    <Stack direction="row" spacing={2} sx={{ justifyContent: 'space-between', borderTop: strong ? 1 : 0, borderColor: 'divider', pt: strong ? 0.75 : 0 }}>
      <Typography variant="body2" sx={sx}>{label}</Typography>
      <Typography variant="body2" sx={{ ...sx, fontVariantNumeric: 'tabular-nums', whiteSpace: 'nowrap' }}>{value}</Typography>
    </Stack>
  );
}

/** How amounts are written: as the organization does in the portal, as the shop does on its page. */
export type Money = (amount: number) => string;
const own: Money = (amount) => formatMoney(amount);

/** Each step from the items to the total. What is zero is left out; tax that prices already include is named so. `left`: of an order that is not placed yet, what store credit does not pay. */
export function Totals({ of, paid, refunded, due, left, money = own }: Readonly<{ of: Omit<Figures, 'pointsEarned' | 'shippingTax' | 'tax'>; paid?: number; refunded?: number; due?: number; left?: number; money?: Money }>) {
  const { minus, amount } = of.roundOff;
  return (
    <Stack spacing={0.5}>
      <Sum label="Items" value={money(of.subtotal)} />
      {of.discount > 0 && <Sum label="Discount" value={`− ${money(of.discount)}`} />}
      {of.pointsUsed > 0 && <Sum label={`${of.pointsUsed} points`} value={`− ${money(of.pointsWorth)}`} />}
      {of.onlineOff > 0 && <Sum label="Paying online" value={`− ${money(of.onlineOff)}`} />}
      {of.shippingName && <Sum label={of.shippingName} value={of.shipping > 0 ? money(of.shipping) : 'Free'} />}
      {of.fee > 0 && <Sum label="Paying on delivery" value={money(of.fee)} />}
      {of.taxes.map((t) => <Sum key={`${t.name}-${t.rate}`} label={`${t.name} ${t.rate}%${of.pricesIncludeTax ? ' (in the price)' : ''}`} value={money(t.tax)} />)}
      {amount > 0 && <Sum label="Rounding" value={`${minus ? '− ' : ''}${money(amount)}`} />}
      <Sum label="Total" value={money(of.total)} strong />
      {left !== undefined && of.creditUsed > 0 && <><Sum label="Store credit" value={`− ${money(of.creditUsed)}`} /><Sum label="Still to pay" value={money(left)} strong /></>}
      {!!paid && <Sum label="Paid" value={money(paid)} />}
      {!!refunded && <Sum label="Given back" value={`− ${money(refunded)}`} />}
      {!!due && <Sum label="Still to pay" value={money(due)} strong />}
    </Stack>
  );
}
