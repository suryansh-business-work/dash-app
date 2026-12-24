/** Orders: those that are open, the oldest first, and those closed in the last twelve hours. */
import { Card, formatMoney, Loaded, moment, Page, refTitle, Rows, Side, Stat, useApi, usePolling, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import type { Board } from './api.ts';
import { Choice, useBranch } from './common.tsx';
import { NewOrder } from './NewOrder.tsx';
import { OrderView } from './OrderView.tsx';

function Table({ label, empty, rows, onOpen }: Readonly<{ label: string; empty: string; rows: PortalRecord[]; onOpen: (o: PortalRecord) => void }>) {
  return (
    <Rows
      label={label} empty={empty} rows={rows} id={(o) => o.id} onOpen={onOpen}
      columns={[
        { label: 'Number', cell: (o) => String(o.values.number) }, { label: 'Since', cell: (o) => moment(o.createdAt) }, { label: 'Where', cell: (o) => refTitle(o, 'table') || <Choice field="kind" value={o.values.kind} /> },
        { label: 'Dishes', cell: (o) => String(o.values.items).split('\n').join(', ') }, { label: 'Status', cell: (o) => <Choice value={o.values.status} /> },
        { label: 'Payment', cell: (o) => <Choice field="payment" value={o.values.payment} /> }, { label: 'Total', cell: (o) => formatMoney(Number(o.values.total)), end: true },
      ]}
    />
  );
}

function List({ title }: Readonly<{ title: string }>) {
  const { api, branch, go, picker } = useBranch('orders');
  const state = useApi<Board>(api('orders', { branch }));
  usePolling(state.reload, { intervalMs: 15_000 });
  const open = (o: PortalRecord) => go(`/${o.id}`);
  return (
    <Page title={title} description="Orders from the team, the table QR codes and the app come here." actions={<>{picker}<Button variant="contained" onClick={() => go(`/new${branch && `?branch=${branch}`}`)}>New order</Button></>}>
      <Loaded state={state}>
        {(b) => (
          <>
            <Side columns={3}>
              <Stat label="Waiting for a yes" value={b.open.filter((o) => o.values.status === 'placed').length} /><Stat label="Open" value={b.open.length} /><Stat label="Completed in twelve hours" value={formatMoney(b.taken)} />
            </Side>
            <Card title="Open orders"><Table label="Open orders" empty="No open orders." rows={b.open} onOpen={open} /></Card>
            <Card title="Closed lately"><Table label="Closed lately" empty="Nothing closed yet." rows={b.done} onOpen={open} /></Card>
          </>
        )}
      </Loaded>
    </Page>
  );
}

export function Orders({ title }: Readonly<{ title: string }>) {
  const { parts: [id], branch, branches } = useBranch('orders');
  if (id === 'new') {
    const first = branch || (branches.length === 1 ? branches[0]!.value : '');
    return <NewOrder key={first} first={first} />;
  }
  return id ? <OrderView key={id} id={id} /> : <List title={title} />;
}
