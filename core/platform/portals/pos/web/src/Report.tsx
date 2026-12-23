/** Sales and visitors: takings by day, hour, cashier, item and payment type, with a CSV of each table. */
import { Card, useApi, withQuery } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { Loaded, money, Page, Picker, useDesk, useOptions } from './common.tsx';

type Row = { key: string; name: string; bills: number; qty: number; total: number };
export type Report = {
  bills: number; takings: number; discounts: number; tax: number; refunded: number; voided: number; average: number;
  visitors: { bills: number; customers: number; walkIns: number };
  byDay: Row[]; byHour: Row[]; byStaff: Row[]; byItem: Row[]; byPayment: Row[];
};

const TABLES: ReadonlyArray<readonly [keyof Report, string, string]> = [
  ['byDay', 'day', 'By day'], ['byHour', 'hour', 'By hour'], ['byStaff', 'staff', 'By cashier'], ['byItem', 'item', 'By item'], ['byPayment', 'payment', 'By payment type'],
];

const iso = (d: Date) => d.toISOString().slice(0, 10);

function Rows({ title, rows }: Readonly<{ title: string; rows: Row[] }>) {
  return (
    <Card title={title}>
      <Table size="small" aria-label={title}>
        <TableHead><TableRow><TableCell>Name</TableCell><TableCell align="right">Bills</TableCell><TableCell align="right">Quantity</TableCell><TableCell align="right">Total</TableCell></TableRow></TableHead>
        <TableBody>
          {rows.map((r) => <TableRow key={r.key}><TableCell>{r.name || '(none)'}</TableCell><TableCell align="right">{r.bills}</TableCell><TableCell align="right">{r.qty}</TableCell><TableCell align="right">{money(r.total)}</TableCell></TableRow>)}
        </TableBody>
      </Table>
    </Card>
  );
}

export function ReportPage({ title }: Readonly<{ title: string }>) {
  const desk = useDesk();
  const [from, setFrom] = useState(() => iso(new Date(Date.now() - 6 * 86_400_000)));
  const [to, setTo] = useState(() => iso(new Date()));
  const [outlet, setOutlet] = useState('');
  const outlets = useOptions('outlets');
  const query = new URLSearchParams({ from, to, outlet }).toString();
  const state = useApi<Report>(withQuery(desk.url('report'), query));
  return (
    <Page title={title} description="Bills that were not voided, for the days you pick.">
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <TextField size="small" type="date" label="From" value={from} onChange={(e) => setFrom(e.target.value)} slotProps={{ inputLabel: { shrink: true } }} />
        <TextField size="small" type="date" label="To" value={to} onChange={(e) => setTo(e.target.value)} slotProps={{ inputLabel: { shrink: true } }} />
        <Picker label="Outlet" value={outlet} options={[{ value: '', label: 'All outlets' }, ...outlets]} onChange={setOutlet} />
      </Stack>
      <Loaded state={state}>
        {(r) => (
          <Stack spacing={2}>
            <Card title="Summary">
              <div>{r.bills} bills · takings {money(r.takings)} · average {money(r.average)}</div>
              <div>Discounts {money(r.discounts)} · tax {money(r.tax)} · given back {money(r.refunded)} · {r.voided} voided</div>
              <div>Visitors: {r.visitors.customers} known customers and {r.visitors.walkIns} walk-ins</div>
            </Card>
            {TABLES.map(([key, by, label]) => (
              <Stack key={by} spacing={1}>
                <Rows title={label} rows={r[key] as Row[]} />
                <Button component="a" href={`${withQuery(desk.url('report.csv'), query)}&by=${by}`} download sx={{ alignSelf: 'flex-start' }}>{`Download ${label.toLowerCase()} as CSV`}</Button>
              </Stack>
            ))}
          </Stack>
        )}
      </Loaded>
    </Page>
  );
}
