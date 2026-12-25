/** The shop's front page: how sales go, what waits for someone, what sells and what runs out. */
import { Card, Empty, formatDate, formatMoney, PartsChart, ScrollBox, SectionHeader, sectionPath, Stat, TrendChart, useApi, usePortal, withQuery } from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import type { Dashboard as Data, TodoKey } from './api.ts';
import { Loaded, nameOf, Photo, RecordLink, useShop } from './common.tsx';

const PERIODS: Array<[number, string]> = [[7, '7 days'], [30, '30 days'], [90, '3 months'], [365, '1 year']];

/** What waits, in the order it should be looked at, and where to do it. */
const TODO: Array<[TodoKey, string, string]> = [
  ['pack', 'Orders to pack', 'orders?selectedtab=pack'],
  ['ship', 'Orders to send', 'orders?selectedtab=packed'],
  ['booking', 'Parcels no courier was booked for', 'shipping?selectedtab=booking'],
  ['pickup', 'Parcels the courier did not fetch', 'shipping?selectedtab=pickup'],
  ['delivery', 'Deliveries that failed', 'shipping?selectedtab=delivery'],
  ['back', 'Parcels that come back or are lost', 'shipping?selectedtab=back'],
  ['deliver', 'On the way', 'orders?selectedtab=shipped'],
  ['unpaid', 'Orders with money due', 'orders?selectedtab=unpaid'],
  ['owed', 'Cancelled orders to refund', 'orders?selectedtab=cancelled'],
  ['returns', 'Open returns', 'returns'],
  ['reviews', 'Reviews to check', 'reviews?selectedtab=pending'],
  ['out', 'Products out of stock', 'stock?selectedtab=out'],
  ['low', 'Variants running low', 'stock?selectedtab=low'],
  ['expiring', 'Batches past or near their date', 'stock?selectedtab=expiring'],
];

/** "12% more than the 30 days before". */
export function against(now: number, before: number, days: number): string {
  if (before === 0) return now === 0 ? 'Nothing yet' : `None in the ${days} days before`;
  const change = Math.round(((now - before) / before) * 100);
  if (change === 0) return `Like the ${days} days before`;
  return `${Math.abs(change)}% ${change > 0 ? 'more' : 'less'} than the ${days} days before`;
}

function Figures({ data }: Readonly<{ data: Data }>) {
  const money = (amount: number) => formatMoney(amount, data.currency);
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(180px, 1fr))', gap: 1.5 }}>
      <Stat label="Sales" value={money(data.sales)} hint={against(data.sales, data.salesBefore, data.days)} />
      <Stat label="Orders" value={data.orders} hint={against(data.orders, data.ordersBefore, data.days)} />
      <Stat label="Average order" value={money(data.average)} hint={against(data.average, data.averageBefore, data.days)} />
      <Stat label="Pieces sold" value={data.units} />
      <Stat label="Customers who bought" value={data.buyers} hint={`${data.newCustomers} new in the shop`} />
      <Stat label="Given back" value={money(data.refunded)} hint={`${data.cancelled} cancelled`} />
    </Box>
  );
}

function Todo({ todo }: Readonly<{ todo: Data['todo'] }>) {
  const { org } = usePortal();
  const waiting = TODO.filter(([key]) => todo[key] > 0);
  return (
    <Card title="Waiting for you">
      {waiting.length === 0 ? <Empty>All done. Nothing waits for you.</Empty> : (
        <Stack component="ul" sx={{ listStyle: 'none', m: 0, p: 0 }}>
          {waiting.map(([key, label, to]) => (
            <Stack component="li" key={key} direction="row" sx={{ py: 0.5, borderBottom: 1, borderColor: 'divider', '&:last-child': { borderBottom: 0 } }}>
              <Link component={RouterLink} to={`${sectionPath(org.slug, undefined)}/${to}`} sx={{ flexGrow: 1 }}>{label}</Link>
              <Typography variant="body2" sx={{ fontWeight: 650 }}>{todo[key]}</Typography>
            </Stack>
          ))}
        </Stack>
      )}
    </Card>
  );
}

function TopProducts({ data }: Readonly<{ data: Data }>) {
  return (
    <Card title="Best sellers">
      {data.topProducts.length === 0 ? <Empty>No sales in these days.</Empty> : (
        <ScrollBox label="Best sellers">
          <Table size="small" aria-label="Best sellers">
            <TableHead><TableRow><TableCell>Product</TableCell><TableCell align="right">Pieces</TableCell><TableCell align="right">Sales</TableCell></TableRow></TableHead>
            <TableBody>
              {data.topProducts.map((p) => (
                <TableRow key={p.product}>
                  <TableCell><Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}><Photo id={p.image} size={28} /><RecordLink section="products" id={p.product}>{p.name}</RecordLink></Stack></TableCell>
                  <TableCell align="right">{p.units}</TableCell>
                  <TableCell align="right">{formatMoney(p.sales, data.currency)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

function LowStock({ rows }: Readonly<{ rows: Data['lowStock'] }>) {
  return (
    <Card title="Running low">
      {rows.length === 0 ? <Empty>Every product has enough stock.</Empty> : (
        <ScrollBox label="Running low">
          <Table size="small" aria-label="Running low">
            <TableHead><TableRow><TableCell>Product</TableCell><TableCell align="right">Left</TableCell><TableCell align="right">Low at</TableCell></TableRow></TableHead>
            <TableBody>
              {rows.map((r) => (
                <TableRow key={r.variant}>
                  <TableCell><RecordLink section="products" id={r.product}>{nameOf(r)}</RecordLink></TableCell>
                  <TableCell align="right">{r.stock}</TableCell>
                  <TableCell align="right">{r.lowStockAt}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
    </Card>
  );
}

const half = { display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 1.5, alignItems: 'start' };

export function Dashboard({ title }: Readonly<{ title: string }>) {
  const { org, definition } = usePortal();
  const { api } = useShop();
  const [days, setDays] = useState(30);
  const query = new URLSearchParams({ days: String(days), offset: String(-new Date().getTimezoneOffset()) }).toString();
  const state = useApi<Data>(withQuery(`${api}/dashboard`, query));
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description={definition.description} actions={(
        <>
          <ToggleButtonGroup exclusive size="small" value={days} onChange={(_, next: number | null) => setDays(next ?? days)} aria-label="Period">
            {PERIODS.map(([value, label]) => <ToggleButton key={value} value={value}>{label}</ToggleButton>)}
          </ToggleButtonGroup>
          <Button component={RouterLink} to={`${sectionPath(org.slug, 'orders')}/new`} variant="contained" color="inherit" startIcon={<Add />}>New order</Button>
        </>
      )} />
      <Loaded state={state}>
        {(data) => (
          <>
            {!data.open && <Alert severity="warning">The shop is closed: it takes no new orders. Open it again in Shop settings.</Alert>}
            <Figures data={data} />
            <Box sx={half}>
              <Card>
                <TrendChart title="Sales per day" description={`${formatDate(data.from)} to ${formatDate(data.to)}`} labels={data.trend.map((t) => t.day)}
                  series={[{ key: 'sales', label: 'Sales', data: data.trend.map((t) => t.sales) }]} format="currency" currency={data.currency} />
              </Card>
              <Todo todo={data.todo} />
              <TopProducts data={data} />
              <LowStock rows={data.lowStock} />
              <Card><PartsChart title="Orders by status" parts={data.byStatus.map((s) => ({ label: s.label, value: s.count }))} /></Card>
              <Card>
                <PartsChart title="Sales by channel" parts={data.byChannel.map((s) => ({ label: s.label, value: s.sales }))} format={(v) => formatMoney(v, data.currency)} />
              </Card>
            </Box>
          </>
        )}
      </Loaded>
    </Stack>
  );
}
