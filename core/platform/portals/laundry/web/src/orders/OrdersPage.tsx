/** Orders: find one by its number, the customer's name or phone, and open it. */
import { Card, moduleApi, listQuery, useApi, useDebounced, usePortal, withQuery, type RecordPage } from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { Choice, Loaded, moment, money, Page, refTitle, Rows, useDesk, useLabels } from '../common.tsx';
import { OrderView } from './OrderView.tsx';

function OrderList({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { go } = useDesk('orders');
  const statuses = useLabels('orders', 'status').options;
  const [text, setText] = useState('');
  const [status, setStatus] = useState('');
  const q = useDebounced(text, 300);
  const state = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'orders'), listQuery({ q, filters: { status }, pageSize: 50, sort: { field: 'createdAt', dir: 'desc' } })));
  return (
    <Page title={title} description="Every order, newest first." actions={<Button variant="contained" color="inherit" startIcon={<Add />} onClick={() => go('', 'counter')}>Take in an order</Button>}>
      <Card>
        <Stack spacing={2}>
          <Stack direction="row" sx={{ gap: 2, flexWrap: 'wrap' }}>
            <TextField size="small" label="Find" placeholder="Number, name or phone" value={text} onChange={(e) => setText(e.target.value)} sx={{ flex: '1 1 240px' }} />
            <TextField
              select size="small" label="Status" value={status} onChange={(e) => setStatus(e.target.value)} sx={{ minWidth: 180 }}
              slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
            >
              <MenuItem value="">Any status</MenuItem>
              {statuses.map((s) => <MenuItem key={s.value} value={s.value}>{s.label}</MenuItem>)}
            </TextField>
          </Stack>
          <Loaded state={state}>
            {(page) => (
              <Rows
                label="Orders" empty="No orders found." rows={page.items} id={(r) => r.id} onOpen={(r) => go(`/${r.id}`)}
                columns={[
                  { label: 'Number', cell: (r) => String(r.values.number) },
                  { label: 'Customer', cell: (r) => String(r.values.customerName ?? '') },
                  { label: 'Branch', cell: (r) => refTitle(r, 'branch') },
                  { label: 'Status', cell: (r) => <Choice module="orders" field="status" value={r.values.status} /> },
                  { label: 'Due at', cell: (r) => moment(r.values.dueAt) },
                  { label: 'Total', cell: (r) => money(r.values.total), end: true },
                  { label: 'To pay', cell: (r) => money(r.values.due), end: true },
                ]}
              />
            )}
          </Loaded>
        </Stack>
      </Card>
    </Page>
  );
}

export function OrdersPage({ title }: Readonly<{ title: string }>) {
  const { parts } = useDesk('orders');
  return parts[0] ? <OrderView id={parts[0]} /> : <OrderList title={title} />;
}
