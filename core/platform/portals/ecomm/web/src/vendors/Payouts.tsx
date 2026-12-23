/** Seller payouts: what the shop owes a seller for delivered orders, the payouts it made with their orders, and what became of each. Staff pay and mark them; a seller reads their own. */
import { formatMoney, notifySuccess, useApi, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { AskDialog, Loaded, Timeline, useShop, type Ask } from '../common.tsx';
import { AnswerList, plain, Tiles } from '../programs/Answers.tsx';
import { Heading, label, send, StatusTabs, View, when } from './parts.tsx';
import type { Owed, Payout, PayoutLine } from './types.ts';

export const PAYOUT_STATUS: Record<string, string> = { pending: 'Waiting', processing: 'On its way', paid: 'Paid', failed: 'Failed', cancelled: 'Cancelled' };

/** The orders a payout holds, or a seller is owed for. */
function Lines({ lines }: Readonly<{ lines: readonly PayoutLine[] }>) {
  if (!lines.length) return <Typography variant="body2">No delivered order waits for a payout.</Typography>;
  return <ul>{lines.map((o) => <li key={o.id}>{o.number} ({when(o.at)}): sales {formatMoney(o.sales)}, commission {formatMoney(o.commission)}, to pay {formatMoney(o.payout)}</li>)}</ul>;
}

const MOVES: Record<string, readonly string[]> = { pending: ['processing', 'paid', 'failed', 'cancelled'], processing: ['paid', 'failed'], failed: ['processing', 'paid', 'cancelled'] };
const MOVE_LABEL: Record<string, string> = { processing: 'On its way', paid: 'Paid', failed: 'Failed', cancelled: 'Cancel the payout' };
const markAsks = (to: string): readonly Ask[] => [
  ...(to === 'paid' ? [{ key: 'reference', label: 'Reference of the transfer', required: true }] : []),
  { key: 'note', label: 'Note', kind: 'long' },
];

/** One payout with its orders and history; a manager moves it on. */
function PayoutView({ id, base, onChanged, onClose }: Readonly<{ id: string; base: string; onChanged: () => void; onClose: () => void }>) {
  const { api, manager } = useShop();
  const state = useApi<Payout>(`${api}/${base}/${id}`);
  const [to, setTo] = useState<string | null>(null);
  const staff = base === 'vendor-payouts';
  return (
    <Loaded state={state}>
      {(p) => to ? (
        <AskDialog title={`${MOVE_LABEL[to]}: ${p.number}`} asks={markAsks(to)} submitLabel={MOVE_LABEL[to]!} danger={to === 'cancelled'} onClose={() => setTo(null)}
          onSubmit={async (v) => { await send(`${api}/vendor-payouts/${id}/status`, { status: to, reference: v.reference ?? '', note: v.note }); notifySuccess('Saved.'); state.reload(); onChanged(); }} />
      ) : (
        <View title={`Payout ${p.number}`} onClose={onClose} actions={staff && manager ? (MOVES[p.status] ?? []).map((m) => <Button key={m} color="inherit" onClick={() => setTo(m)}>{MOVE_LABEL[m]}</Button>) : null}>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            {label(PAYOUT_STATUS, p.status)}
            <Typography variant="body2">{p.vendorName} · {p.count} orders from {when(p.from)} to {when(p.until)}</Typography>
          </Stack>
          <Tiles items={[
            { label: 'Sales', value: formatMoney(p.sales) }, { label: 'Commission', value: formatMoney(p.commission) },
            { label: 'Fee', value: formatMoney(p.fee) }, { label: 'To pay', value: formatMoney(p.net) },
          ]} />
          {p.reference && <Typography variant="body2">Reference: {p.reference}{p.paidAt ? `, paid ${when(p.paidAt)}` : ''}</Typography>}
          {p.note && <Typography variant="body2">{p.note}</Typography>}
          <Heading>Orders</Heading>
          <Lines lines={p.orders} />
          <Heading>What happened</Heading>
          <Timeline events={p.history.map((e) => ({ at: e.at, kind: e.kind, text: e.text, note: '', by: e.by }))} />
        </View>
      )}
    </Loaded>
  );
}

const columns = (staff: boolean): Array<DataColumn<Payout>> => plain([
  { field: 'number', header: 'Payout', hideable: false },
  ...(staff ? [{ field: 'vendorName', header: 'Seller' } as DataColumn<Payout>] : []),
  { field: 'status', header: 'Status', render: (p) => label(PAYOUT_STATUS, p.status) },
  { field: 'count', header: 'Orders', align: 'right' },
  { field: 'net', header: 'To pay', align: 'right', render: (p) => formatMoney(p.net) },
  { field: 'createdAt', header: 'Made', render: (p) => when(p.createdAt) },
]);

/** The payouts of every seller (`staff`), or of the seller who looks. */
export function PayoutList({ staff }: Readonly<{ staff: boolean }>) {
  const { api } = useShop();
  const base = staff ? 'vendor-payouts' : 'seller/payouts';
  const [open, setOpen] = useState<string | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const owed = useApi<Owed>(staff ? null : `${api}/seller/owed`);
  return (
    <Stack spacing={1.5}>
      {!staff && <Loaded state={owed}>{(o) => <Tiles items={[{ label: 'Owed to you', value: formatMoney(o.net), hint: `${o.count} delivered orders not paid out yet` }, { label: 'Commission on them', value: formatMoney(o.commission) }]} />}</Loaded>}
      <StatusTabs name="Payouts by status" statuses={PAYOUT_STATUS}>
        {(status) => <AnswerList<Payout, { items: Payout[]; total: number }> key={status} status={status} path={base} label="Payouts" columns={columns(staff)} reload={reload}
          search="Search number, seller or reference" empty="No payouts here." onOpen={(p) => setOpen(p.id)} rowLabel={(p) => p.number} />}
      </StatusTabs>
      {open && <PayoutView id={open} base={base} onChanged={() => reload.current?.()} onClose={() => setOpen(null)} />}
    </Stack>
  );
}

const PAY: readonly Ask[] = [
  { key: 'fee', label: 'Fee the shop keeps for the transfer', kind: 'amount' },
  { key: 'until', label: 'Only orders placed until', kind: 'day', help: 'Left empty, every delivered order.' },
  { key: 'note', label: 'What the seller reads', kind: 'long' },
];

/** Pays a seller what delivered orders owe them; Finance is told. */
export function PayDialog({ seller, name, onDone, onClose }: Readonly<{ seller: string; name: string; onDone: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const owed = useApi<Owed>(`${api}/vendors/${seller}/owed`);
  return (
    <Loaded state={owed}>
      {(o) => (
        <AskDialog title={`Pay ${name}`} asks={PAY} submitLabel="Pay out" onClose={onClose}
          description={<><Typography variant="body2">Owed now: {formatMoney(o.net)} for {o.count} delivered orders (sales {formatMoney(o.sales)}, commission {formatMoney(o.commission)}).</Typography><Lines lines={o.orders} /></>}
          onSubmit={async (v) => { await send(`${api}/vendors/${seller}/payouts`, { fee: v.fee ? Number(v.fee) : 0, until: v.until, note: v.note }); notifySuccess('The payout was made and Finance was told.'); onDone(); }} />
      )}
    </Loaded>
  );
}
