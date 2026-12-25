/** What the QR code of a table opens (`/t/<organization>/<code>`), without sign-in: the menu, ordering, calling the staff and paying. */
import {
  ApiError, Card, ColorModeProvider, errorMessage, Form, formatMoney, FormPhone, FormSubmit, FormText, Loading, request, rules, StatusChip, useApi, usePolling, useSchemaForm, y, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { TablePage } from './api.ts';
import { Chosen, lines, MenuList, type Picked } from './Basket.tsx';

export type At = { org: string; code: string };
/** The table an address opens, or null for the portal itself. */
export function tableOf(pathname: string): At | null {
  const found = /^\/t\/([a-z0-9-]+)\/([A-Za-z0-9]{12})\/?$/.exec(pathname);
  return found && { org: found[1]!, code: found[2]! };
}

const STATUS: Readonly<Record<string, [string, Tone]>> = {
  placed: ['Waiting for the staff', 'warn'], accepted: ['Accepted', 'info'], preparing: ['Being made', 'info'], ready: ['Ready', 'good'], served: ['Served', 'good'],
};
const CALLS = [{ what: 'waiter', label: 'Call the waiter' }, { what: 'water', label: 'Ask for water' }, { what: 'bill', label: 'Ask for the bill' }];

export const guestSchema = y.object({ guestName: rules.text(100), guestPhone: rules.phone(), note: rules.text(500) });

function Checkout({ picked, page, send, onChange }: Readonly<{ picked: Picked[]; page: TablePage; send: (path: string, body: object) => Promise<unknown>; onChange: (p: Picked[], said?: string) => void }>) {
  const form = useSchemaForm(guestSchema, {
    defaultValues: { guestName: '', guestPhone: '', note: '' },
    onSubmit: async (v) => { await send('orders', { ...v, lines: lines(picked) }); onChange([], 'Your order is with the staff.'); },
  });
  return (
    <Card title="Your order">
      <Form form={form} label="Your order">
        <Chosen picked={picked} currency={page.currency} onChange={onChange} />
        <FormText name="guestName" label="Your name" />
        <FormPhone name="guestPhone" label="Phone" hint="To hear when it is ready." />
        <FormText name="note" label="Note for the kitchen" />
        <Box><FormSubmit busyLabel="Sending…">Order</FormSubmit></Box>
      </Form>
    </Card>
  );
}

function Table({ at, page, reload }: Readonly<{ at: At; page: TablePage; reload: () => void }>) {
  const [picked, setPicked] = useState<Picked[]>([]);
  const [said, setSaid] = useState('');
  const [problem, setProblem] = useState('');
  const send = async <T,>(path: string, body: object): Promise<T> => {
    const answer = await request<T>(`/api/public/dine/${at.org}/table/${at.code}/${path}`, { method: 'POST', body });
    reload();
    return answer;
  };
  const press = async (work: () => Promise<string>) => {
    setProblem('');
    try { setSaid(await work()); } catch (error) { setProblem(errorMessage(error)); }
  };
  const call = (what: string) => press(async () => { await send('call', { what }); return 'The staff knows.'; });
  const pay = (id: string) => press(async () => { await send(`pay/${id}`, { back: window.location.href }); return 'The payment page is being made. Its button comes in a moment.'; });
  return (
    <Stack spacing={2}>
      <Box><Typography variant="h1">{page.restaurant.name}</Typography><Typography color="text.secondary">Table {page.table.name}</Typography></Box>
      {said && <Alert severity="success" onClose={() => setSaid('')}>{said}</Alert>}
      {problem && <Alert severity="error">{problem}</Alert>}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        {CALLS.map((c) => <Button key={c.what} variant="outlined" color="inherit" disabled={page.table.call === c.what} onClick={() => void call(c.what)}>{c.label}</Button>)}
      </Stack>
      {page.orders.map((o) => {
        const [label, tone] = STATUS[o.status]!;
        return (
          <Card key={o.id} title={o.number} action={<StatusChip label={label} tone={tone} />}>
            <Stack spacing={1}>
              <Typography sx={{ whiteSpace: 'pre-line' }}>{o.items}</Typography>
              <Typography sx={{ fontWeight: 650 }}>With tax: {formatMoney(o.total, page.currency)}{o.due === 0 && ', paid'}</Typography>
              {page.payOnline && o.due > 0 && o.status !== 'placed' && (o.page?.url
                ? <Box><Button variant="contained" href={o.page.url}>Pay {formatMoney(o.due, page.currency)}</Button></Box>
                : <Box><Button variant="contained" onClick={() => void pay(o.id)}>Pay online</Button></Box>)}
            </Stack>
          </Card>
        );
      })}
      {!page.restaurant.open && <Alert severity="info">The kitchen is closed now. It opens at {page.restaurant.opens}.</Alert>}
      {picked.length > 0 && <Checkout picked={picked} page={page} send={send} onChange={(p, done = '') => { setPicked(p); setSaid(done); }} />}
      <MenuList categories={page.categories} org={at.org} currency={page.currency} onAdd={(p) => setPicked([...picked, p])} />
    </Stack>
  );
}

function Opened({ at }: Readonly<{ at: At }>) {
  const state = useApi<TablePage>(`/api/public/dine/${at.org}/table/${at.code}`);
  usePolling(state.reload, { intervalMs: 8000 });
  if (state.data) return <Table at={at} page={state.data} reload={state.reload} />;
  if (!state.error) return <Loading />;
  const gone = state.error instanceof ApiError && state.error.status === 404;
  return <Alert severity="info">{gone ? 'This code is no longer in use. Please ask the staff.' : 'The menu could not be opened. Please try again in a moment.'}</Alert>;
}

export const GuestPage = ({ at }: Readonly<{ at: At }>) => (
  <ColorModeProvider>
    <Box component="main" sx={{ minHeight: '100vh', maxWidth: 720, mx: 'auto', bgcolor: 'background.default', py: { xs: 2, sm: 4 }, px: 2 }}><Opened at={at} /></Box>
  </ColorModeProvider>
);
