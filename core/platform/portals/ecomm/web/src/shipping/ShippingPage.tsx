/** The section for parcels that need somebody: not booked, not fetched, not delivered or coming back, the oldest first. */
import { errorMessage, formatDateTime, notifyError, request, SectionHeader, type BulkAction, type DataColumn } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { useMemo, useRef, useState } from 'react';
import type { CourierLine, Need, Needs, Order } from '../api.ts';
import { act, RecordLink, useShop } from '../common.tsx';
import { CASE_LABELS } from '../labels.ts';
import { PARCEL_LABELS } from '../parcel.tsx';
import { Answers, Chip, plain, Tiles } from '../programs/Answers.tsx';
import { AnswerButtons } from './answers.tsx';
import { sendOut } from './many.ts';

/** How the connection stands that parcels go out with; nothing before Integrations said anything. */
function Connection({ line }: Readonly<{ line: CourierLine }>) {
  const works = line.state === 'working' && !line.low;
  return (
    <Alert severity={works ? 'success' : 'warning'} role="status" sx={{ overflowWrap: 'anywhere' }}>
      Courier connection{line.provider && ` (${line.provider})`}: {line.message}
      {line.low && ` ${line.low.text} That was on ${formatDateTime(new Date(line.low.at).toISOString())}. Fill the wallet at the courier: without money nothing is booked.`}
    </Alert>
  );
}

export function ShippingPage({ title }: Readonly<{ title: string }>) {
  const { api } = useShop();
  const [answer, setAnswer] = useState<Needs | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const columns = useMemo<Array<DataColumn<Need>>>(() => {
    const changed = () => reload.current?.();
    const settle = (n: Need) => act(() => request<Order>(`${api}/orders/${n.order}/parcel/done?n=${n.n}`, { method: 'POST', body: {} }), `${n.number} is off the list.`).then((worked) => worked && changed());
    return plain([
      { field: 'number', header: 'Order', hideable: false, render: (n) => <RecordLink section="orders" id={n.order}>{n.number}</RecordLink> },
      { field: 'case', header: 'What is wrong', render: (n) => <Chip labels={CASE_LABELS} value={n.case} /> },
      { field: 'text', header: 'The courier says', minWidth: 220, value: (n) => n.error || n.text || PARCEL_LABELS[n.status] },
      { field: 'customerName', header: 'Customer', value: (n) => [n.customerName, n.city].filter(Boolean).join(', ') },
      { field: 'phone', header: 'Phone', render: (n) => n.phone && <Link href={`tel:${n.phone}`}>{n.phone}</Link> },
      { field: 'courier', header: 'Courier', render: (n) => (n.trackingUrl ? <Link href={n.trackingUrl} target="_blank" rel="noopener noreferrer">{n.courier} {n.awb}</Link> : `${n.courier} ${n.awb}`) },
      { field: 'since', header: 'Since', render: (n) => formatDateTime(new Date(n.since).toISOString()) },
      {
        field: 'answer', header: 'What to do', type: 'actions', minWidth: 220,
        render: (n) => (n.waiting ? 'Waiting for the courier' : (
          <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>
            {n.case === 'delivery' && <AnswerButtons id={n.order} n={n.n} number={n.number} onAnswered={changed} />}
            {n.case === 'booking' && <Button size="small" variant="outlined" color="inherit" aria-label={`Book again: ${n.number}`} onClick={() => void sendOut(api, [n.order]).catch((error: unknown) => notifyError(errorMessage(error))).then(changed)}>Book again</Button>}
            <Button size="small" color="inherit" aria-label={`Seen to: ${n.number}`} onClick={() => void settle(n)}>Seen to</Button>
          </Stack>
        )),
      },
    ]);
  }, [api]);
  const bulk = useMemo<Array<BulkAction<Need>>>(() => [{
    id: 'book', label: 'Book the courier again', scopes: ['rows'], confirm: (n) => `Book the recommended courier for ${n === 1 ? 'this order' : `these ${n} orders`}? Each booking costs what the courier asks.`,
    run: (selection) => sendOut(api, (selection as Extract<typeof selection, { kind: 'rows' }>).rows.map((n) => n.order)).finally(() => reload.current?.()),
  }], [api]);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Parcels that wait for an answer from the shop. Parcels that go their way are not here: those are on their orders." />
      {answer?.courier && <Connection line={answer.courier} />}
      {answer && <Tiles items={Object.entries(CASE_LABELS).map(([key, label]) => ({ label, value: answer.counts[key as keyof Needs['counts']] }))} />}
      <Answers<Need, Needs> path="shipping" label="Parcels" columns={columns} tabs={CASE_LABELS} onAnswer={setAnswer} reload={reload} rowLabel={(n) => n.number} bulk={bulk}
        search="Search order, customer, courier or tracking number" empty="No parcel needs you. Good." />
    </Stack>
  );
}
