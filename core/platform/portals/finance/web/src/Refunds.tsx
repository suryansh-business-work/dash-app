/**
 * Refunds: every one with its steps. Finance sends a refund through the gateway, or marks it sent, paid back or failed,
 * sends a failed one again, or drops it, which gives its amount back to the payment. An open refund shows how it is made up, the order it is for, the
 * payment's other refunds and whether it is stuck.
 */
import { DetailDrawer, errorMessage, formatDate, formatMoney, FormDialog, FormText, KeyValues, ModuleDataTable, notifyError, notifySuccess, PanelSection, request, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, type DataColumn, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useRef, useState } from 'react';
import { jsonList, num, str } from './api.ts';
import { stepRefund, type Step } from './billing.ts';
import { Loaded, ReadOnlyNote, Status, useManager } from './common.tsx';
import { refundDetailPath, sendToGateway, type RefundDetail } from './desk.ts';
import { Row } from './Invoices.tsx';
import { PaymentDrawer } from './PaymentDetail.tsx';
import { RefundParts } from './RefundParts.tsx';
import { refundStepSchema } from './schemas.ts';
import { Trail } from './Trail.tsx';

type Outcome = 'processing' | 'refunded' | 'failed' | 'dropped';
const DONE: Record<string, string> = { asked: 'Asked for', processing: 'Sent', refunded: 'Paid back', failed: 'Failed', dropped: 'Dropped' };
const STEPS: Array<{ outcome: Outcome; label: string; from: string[]; note: boolean }> = [
  { outcome: 'processing', label: 'Mark as sent', from: ['requested'], note: false },
  { outcome: 'processing', label: 'Send again', from: ['failed'], note: false },
  { outcome: 'refunded', label: 'Mark as paid back', from: ['requested', 'processing'], note: false },
  { outcome: 'failed', label: 'Mark as failed', from: ['requested', 'processing'], note: true },
  { outcome: 'dropped', label: 'Drop', from: ['requested', 'failed'], note: true },
];

export const isFull = (r: PortalRecord): boolean => num(r.values.amount) !== null && num(r.values.amount) === num(r.values.orderTotal);

/** The kept steps as a trail. */
export const stepsOf = (r: PortalRecord): Step[] =>
  jsonList<{ at: string; by: string; action: string; note?: string }>(r.values.log).map((l) => ({ at: l.at, by: l.by, kind: 'refund', amount: null, what: [DONE[l.action] ?? l.action, l.note].filter(Boolean).join(': ') }));

export const withShare = (columns: DataColumn<PortalRecord>[]): DataColumn<PortalRecord>[] => {
  const share: DataColumn<PortalRecord> = { field: 'share', header: 'Part', sortable: false, filterable: false, value: (r) => (isFull(r) ? 'Full' : 'Partial'), render: (r) => <StatusChip label={isFull(r) ? 'Full' : 'Partial'} tone={isFull(r) ? 'neutral' : 'info'} /> };
  return columns.flatMap((c) => (c.field === 'amount' ? [c, share] : [c]));
};

export function Refunds({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const manager = useManager();
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const refetch = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Money going back to customers, step by step. Start a refund from its payment." />
      {!manager && <ReadOnlyNote />}
      <ModuleDataTable
        module={definition.modules.find((m) => m.id === 'refunds')!} tableId="finance.refunds" refetchRef={refetch} columns={withShare}
        rowLabel={(r) => str(r.values.reference)} onRowClick={setOpen} emptyText="No refund yet."
      />
      {open && <RefundDrawer refund={open} onClose={() => setOpen(null)} onChange={() => refetch.current!()} />}
    </Stack>
  );
}

/** One refund with what can be done about it. The rentals' page opens a deposit's refund here too. */
export function RefundDrawer({ refund, onClose, onChange }: Readonly<{ refund: PortalRecord; onClose: () => void; onChange: () => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [open, setOpen] = useState(refund);
  const [payment, setPayment] = useState<string | null>(null);
  const [step, setStep] = useState<(typeof STEPS)[number] | null>(null);
  const [sending, setSending] = useState(false);
  const v = open.values;
  const changed = (r: PortalRecord) => {
    setOpen(r);
    onChange();
  };
  const send = async () => {
    setSending(true);
    try {
      const { skipped } = await sendToGateway(org.slug, 'refunds', [open.id]);
      if (skipped[0]) notifyError(skipped[0].why);
      else notifySuccess('The gateway is asked to send it.');
      changed((await request<RefundDetail>(refundDetailPath(org.slug, open.id))).record);
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setSending(false);
    }
  };
  const sendable = manager && str(v.mode) === 'to-source' && ['requested', 'failed'].includes(str(v.status));
  return (
    <>
      <DetailDrawer
        open onClose={onClose} title={str(v.reference)} subtitle={str(v.customer)} actions={<Status value={v.status} />}
        footer={(
          <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
            {sendable && <Button size="small" variant="contained" color="inherit" disabled={sending} onClick={() => void send()}>Send through the gateway</Button>}
            {manager && STEPS.filter((s) => s.from.includes(str(v.status))).map((s) => <Button key={s.label} size="small" color={s.outcome === 'dropped' ? 'error' : 'inherit'} onClick={() => setStep(s)}>{s.label}</Button>)}
            {str(v.payment) && <Button size="small" color="inherit" onClick={() => setPayment(str(v.payment))}>Open the payment</Button>}
          </Stack>
        )}
      >
        {str(v.error) && <Alert severity="error" sx={{ mb: 2 }}>{str(v.error)}</Alert>}
        <KeyValues items={[
          ['Amount', formatMoney(num(v.amount))], ['Of', formatMoney(num(v.orderTotal))], ['Part', isFull(open) ? 'Full' : 'Partial'], ['Times sent', num(v.attempts) ?? 0],
          ['Reason', str(v.reason)], ['Refund reference', str(v.gatewayRefundId)], ['Asked by', str(v.initiatedBy)], ['Customer email', str(v.customerEmail)],
        ]} />
        <RefundPage key={open.version} id={open.id} />
        <PanelSection title="Steps"><Trail steps={stepsOf(open)} /></PanelSection>
      </DetailDrawer>
      {step && <StepDialog refund={open} step={step} onClose={() => setStep(null)} onDone={(r) => { setStep(null); changed(r); }} />}
      {payment && <PaymentDrawer id={payment} onClose={() => setPayment(null)} onChange={onChange} />}
    </>
  );
}

/** What the refund alone does not say: its parts, its order and the payment's other refunds. */
function RefundPage({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const detail = useApi<RefundDetail>(refundDetailPath(org.slug, id));
  return (
    <Loaded from={detail}>
      {({ stuckSince, breakdown, order, others }) => (
        <>
          {stuckSince && <Alert severity="warning" sx={{ mt: 2 }}>{`Stuck: nothing happened since ${formatDate(stuckSince.slice(0, 10))}. Ask the bank or gateway, then mark it.`}</Alert>}
          {breakdown && <PanelSection title="How it is made up"><RefundParts parts={breakdown} /></PanelSection>}
          {order && (
            <PanelSection title="The order">
              <KeyValues items={[
                ['Order', order.number], ['Items', order.items], ['Why', order.reason], ['Total', formatMoney(order.total)], ['Paid', formatMoney(order.paid)], ['Refunded so far', formatMoney(order.refunded)],
              ]} />
            </PanelSection>
          )}
          {others.length > 0 && (
            <PanelSection title="Other refunds of this payment">
              {others.map((r) => <Row key={r.id} title={`${str(r.values.reference)} · ${formatMoney(num(r.values.amount))}`} note={str(r.values.reason)}><Status value={r.values.status} /></Row>)}
            </PanelSection>
          )}
        </>
      )}
    </Loaded>
  );
}

function StepDialog({ refund, step, onClose, onDone }: Readonly<{ refund: PortalRecord; step: (typeof STEPS)[number]; onClose: () => void; onDone: (r: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(refundStepSchema(step.note), {
    defaultValues: { reference: str(refund.values.gatewayRefundId), note: '' },
    onSubmit: async (values) => onDone((await stepRefund(org.slug, refund.id, { outcome: step.outcome, ...values })).record),
  });
  return (
    <FormDialog
      form={form} title={`${step.label}: ${str(refund.values.reference)}`} submitLabel={step.label} danger={step.outcome === 'dropped'} onClose={onClose}
      description={step.outcome === 'dropped' ? 'It will not be paid, and its amount can be refunded again on the payment.' : 'This writes down what happened. The money itself moves at your bank or gateway.'}
    >
      {!step.note && <FormText name="reference" label="Reference" hint="The bank's or gateway's number, when there is one." />}
      <FormText name="note" label={step.note ? 'What went wrong' : 'Note'} multiline minRows={2} />
    </FormDialog>
  );
}
