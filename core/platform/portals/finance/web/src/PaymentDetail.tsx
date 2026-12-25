/**
 * One payment: the steps it went through, its amounts and ids, the invoices it pays, its refunds and everything that
 * happened to it, with its receipt and refund. A step that failed is tried again from here, and one nobody heard of again is
 * settled by what the bank says.
 */
import { DetailDrawer, errorMessage, formatDate, formatDateTime, formatMoney, FormDialog, FormSelect, FormText, KeyValues, notifyError, notifySuccess, PanelSection, StatusChip, useApi, usePortal, useSchemaForm, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { num, str } from './api.ts';
import { downloadPdf, paymentPath, sendReceipt, type PaymentDetailData } from './billing.ts';
import { attempt, Empty, Loaded, Status, useManager } from './common.tsx';
import { askGateway, retrySteps, settlePayment, type PaymentStep } from './desk.ts';
import { Row } from './Invoices.tsx';
import { leftToRefund, RefundDialog } from './RefundDialog.tsx';
import { settlePaymentSchema } from './schemas.ts';
import { Trail } from './Trail.tsx';

/** Who asked when nobody did: the daily question about failed payments. */
const ITSELF = 'finance@events';
const TAKEN = ['success', 'partially-refunded', 'refunded'];

export function PaymentDrawer({ id, onClose, onChange }: Readonly<{ id: string; onClose: () => void; onChange: () => void }>) {
  const { org } = usePortal();
  const loaded = useApi<PaymentDetailData>(paymentPath(org.slug, id));
  const manager = useManager();
  const [refunding, setRefunding] = useState(false);
  const [settling, setSettling] = useState(false);
  const d = loaded.data;
  const v = d?.record.values ?? {};
  const taken = TAKEN.includes(str(v.status));
  const changed = () => { loaded.reload(); onChange(); };
  const [trying, setTrying] = useState(false);
  const again = async (steps: string[]) => {
    setTrying(true);
    try {
      const { failed } = await retrySteps(org.slug, id, steps);
      if (failed[0]) notifyError(`Not everything worked: ${failed[0].why}`);
      else notifySuccess('Tried again. The result shows here when it comes.');
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setTrying(false);
      changed();
    }
  };
  const waits = manager && str(v.status) === 'pending';
  const askIt = manager && str(v.gatewayPaymentId) && (
    <Button size="small" color="inherit" onClick={() => void attempt(() => askGateway(org.slug, 'payments', id), 'The gateway is asked. Its answer shows here by itself.', changed)}>Ask the gateway</Button>
  );
  return (
    <DetailDrawer
      open onClose={onClose} title={str(v.reference) || 'Payment'} subtitle={str(v.customer)} actions={d && <Status value={v.status} />}
      footer={(waits || taken || askIt) && (
        <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
          {waits && <Button size="small" variant="contained" color="inherit" onClick={() => setSettling(true)}>Record what happened</Button>}
          {taken && manager && leftToRefund(d!.record) > 0 && <Button size="small" variant="contained" color="inherit" onClick={() => setRefunding(true)}>Refund</Button>}
          {taken && manager && str(v.customerEmail) && <Button size="small" color="inherit" onClick={() => void attempt(() => sendReceipt(org.slug, id), 'The receipt is on its way.', changed)}>Email receipt</Button>}
          {taken && <Button size="small" color="inherit" onClick={() => void downloadPdf(paymentPath(org.slug, id, '/receipt'), `receipt-${str(v.reference)}.pdf`).catch((e: unknown) => notifyError(errorMessage(e)))}>Receipt PDF</Button>}
          {askIt}
        </Stack>
      )}
    >
      <Loaded from={loaded}>{(detail) => <PaymentBody detail={detail} onRetry={manager ? (steps) => void again(steps) : undefined} busy={trying} />}</Loaded>
      {settling && <SettleDialog id={id} reference={str(v.reference)} onClose={() => setSettling(false)} onDone={() => { setSettling(false); changed(); }} />}
      {refunding && <RefundDialog payment={d!.record} onClose={() => setRefunding(false)} onDone={() => { setRefunding(false); changed(); }} />}
    </DetailDrawer>
  );
}

const STEPS: Record<string, string> = { made: 'Payment asked for', authorised: 'Held on the customer’s card', received: 'Money received', failed: 'Payment failed', refunded: 'Money given back', refund: 'Refund not sent', matched: 'Matched to an invoice', receipt: 'Receipt sent' };
const STATES: Record<PaymentStep['state'], [string, Tone]> = { done: ['Done', 'good'], waiting: ['Waiting', 'warn'], stuck: ['Stuck', 'bad'], failed: ['Failed', 'bad'] };

type Retrying = Readonly<{ onRetry?: (steps: string[]) => void; busy?: boolean }>;
const nameOf = (s: PaymentStep) => STEPS[s.step] ?? s.step;

/** The steps a payment goes through, each with where it stands, and a button to try a failed one again. */
function Steps({ steps, onRetry, busy }: Retrying & Readonly<{ steps: readonly PaymentStep[] }>) {
  const open = steps.filter((s) => s.retry);
  return (
    <>
      <Box component="ol" aria-label="Steps of the payment" sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {steps.map((s, i) => (
          <Box component="li" key={i}>
            <Row title={[nameOf(s), typeof s.amount === 'number' && formatMoney(s.amount)].filter(Boolean).join(' · ')} note={[s.at && formatDateTime(s.at), s.by, s.why].filter(Boolean).join(' · ')}>
              <StatusChip label={STATES[s.state][0]} tone={STATES[s.state][1]} />
              {onRetry && s.retry && <Button size="small" disabled={busy} aria-label={`Try again: ${nameOf(s)}`} onClick={() => onRetry([s.retry!])}>Try again</Button>}
            </Row>
          </Box>
        ))}
      </Box>
      {onRetry && open.length > 1 && <Button size="small" color="inherit" disabled={busy} onClick={() => onRetry([])}>Try all again</Button>}
    </>
  );
}

const OUTCOMES = [{ value: 'received', label: 'The money is here' }, { value: 'failed', label: 'It never came' }];

function SettleDialog({ id, reference, onClose, onDone }: Readonly<{ id: string; reference: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(settlePaymentSchema, {
    defaultValues: { outcome: 'received', reference: '', note: '' },
    onSubmit: async (values) => {
      await settlePayment(org.slug, id, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`What happened to ${reference}`} description="Look the payment up at your bank or gateway first." submitLabel="Record" onClose={onClose}>
      <FormSelect name="outcome" label="Outcome" options={OUTCOMES} />
      <FormText name="reference" label="Bank reference" hint="Needed when the money is here." />
      <FormText name="note" label="Where you looked" multiline minRows={2} />
    </FormDialog>
  );
}

/** What is known of a payment; the payment search shows the same. */
export function PaymentBody({ detail: d, onRetry, busy }: Retrying & Readonly<{ detail: PaymentDetailData }>) {
  const v = d.record.values;
  const money = (key: string) => formatMoney(num(v[key]));
  return (
    <>
      {d.progress.stuckSince && <Alert severity="warning" sx={{ mb: 2 }}>{`Stuck: no answer about this payment since ${formatDate(d.progress.stuckSince.slice(0, 10))}.`}</Alert>}
      <PanelSection title="Steps"><Steps steps={d.progress.steps} onRetry={onRetry} busy={busy} /></PanelSection>
      <KeyValues items={[
        ['Total', money('total')], ['Refunded', formatMoney(num(v.refundedAmount) ?? 0)], ['Subtotal', money('subtotal')], ['Tax', money('tax')], ['Platform fee', money('fee')],
        ['Not matched to an invoice', formatMoney(d.free)], ['Paid', str(v.paidAt) && formatDateTime(str(v.paidAt))], ['Method', str(v.method)], ['Gateway', str(v.gateway)], ['Gateway order ID', str(v.gatewayOrderId)],
        ['Gateway payment ID', str(v.gatewayPaymentId)], ['Bank reference', str(v.bankReference)],
        ['Kept by the gateway', num(v.gatewayFee) === null ? '' : money('gatewayFee')], ['Tax in that', num(v.gatewayTax) === null ? '' : money('gatewayTax')],
        ['Settlement', [str(v.settlementId), str(v.settledAt) && formatDateTime(str(v.settledAt))].filter(Boolean).join(', ')], ['Email', str(v.customerEmail)], ['For', str(v.description)], ['Error', str(v.error)],
      ]} />
      {d.order && (
        <PanelSection title={`Order ${d.order.number}`}>
          <KeyValues items={[
            ['Items', d.order.items], ['Order total', formatMoney(d.order.total)], ['Discount', d.order.discount ? formatMoney(d.order.discount) : ''], ['Coupon', d.order.coupon],
            ['Order status', d.order.status], ['Customer', d.order.customer], ['Email the customer', d.order.email && <Link href={`mailto:${d.order.email}`}>{d.order.email}</Link>],
            ['Call the customer', d.order.phone && <Link href={`tel:${d.order.phone}`}>{d.order.phone}</Link>],
          ]} />
        </PanelSection>
      )}
      <PanelSection title="Invoices">
        {d.invoices.length === 0 ? <Empty>It pays no invoice.</Empty> : d.invoices.map((i) => <Row key={i.id} title={i.number} note={formatMoney(i.amount)}><Status value={i.status} /></Row>)}
      </PanelSection>
      <PanelSection title="Refunds">
        {d.refunds.length === 0 ? <Empty>No refund.</Empty> : d.refunds.map((r) => <Row key={r.id} title={`${str(r.values.reference)} · ${formatMoney(num(r.values.amount))}`} note={str(r.values.reason)}><Status value={r.values.status} /></Row>)}
      </PanelSection>
      {d.asked.length > 0 && (
        <PanelSection title="Asked the gateway">{d.asked.map((a) => <Row key={a.at} title={`It says: ${a.said}`} note={[formatDateTime(a.at), a.by !== ITSELF && a.by].filter(Boolean).join(' · ')} />)}</PanelSection>
      )}
      <PanelSection title="What happened"><Trail steps={d.story} /></PanelSection>
    </>
  );
}
