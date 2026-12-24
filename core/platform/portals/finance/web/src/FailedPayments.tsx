/**
 * Failed payments: money a customer says left their account although the payment failed. Finance reviews each case
 * (a rejection, or a case with nothing to refund, needs a note the customer reads), then refunds the approved ones.
 * A case opens with the customer, the payment it is about, the proof the customer sent and what was decided.
 */
import { DetailDrawer, formatDate, formatMoney, FormDialog, FormSelect, FormText, KeyValues, notifySuccess, PanelSection, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, y, type FileValue, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { num, refundFailed, reviewFailed, str } from './api.ts';
import type { Step } from './billing.ts';
import { attempt, Empty, FileLinks, Loaded, Log, Queue, ReadOnlyNote, Rows, Status, useManager, type Column } from './common.tsx';
import { askGateway, evidencePath, verifyFailed, type Evidence } from './desk.ts';
import { DECISIONS } from './Dialogs.tsx';
import { PaymentDrawer } from './PaymentDetail.tsx';
import { ProofReader } from './ProofReader.tsx';
import { failedRefundSchema, failedReviewSchema, words } from './schemas.ts';
import { Trail } from './Trail.tsx';

const COLUMNS: Column[] = [
  { label: 'Customer', value: (r) => str(r.values.customer) },
  { label: 'Error', value: (r) => str(r.values.error) || '—' },
  { label: 'Bank says', value: (r) => str(r.values.verification) },
  { label: 'Refundable', value: (r) => (str(r.values.mode) === 'not-refundable' ? 'No' : 'Yes') },
  { label: 'Amount', value: (r) => formatMoney(num(r.values.amount)), align: 'right' },
];

const CHECKS: Record<string, string> = { pending: 'Not checked', captured: 'Money captured', 'not-captured': 'Not captured', 'reversed-by-bank': 'Reversed by the bank' };

/** What happened to a case, oldest first, from what the case itself keeps. */
export function storyOf(r: PortalRecord): Step[] {
  const v = r.values;
  const step = (at: string, what: string, by: string): Step => ({ at, what, by, kind: 'case', amount: null });
  const decided = { approved: 'Approved', rejected: 'Rejected', refunded: 'Approved', closed: 'Closed' }[str(v.status)];
  return [
    step(r.createdAt, 'Claim received', r.createdBy),
    ...(decided && str(v.decidedAt) ? [step(str(v.decidedAt), [decided, str(v.decisionNote)].filter(Boolean).join(': '), str(v.decidedBy))] : []),
    ...(str(v.status) === 'refunded' ? [step(str(v.statusAt) || r.updatedAt, `Refunded ${str(v.refundReference)}`.trim(), '')] : []),
  ];
}

export function FailedPayments({ title }: Readonly<{ title: string }>) {
  const manager = useManager();
  const [acting, setActing] = useState<{ record: PortalRecord; kind: 'review' | 'refund' } | null>(null);
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [tick, setTick] = useState(0);
  const actions = (record: PortalRecord, kind: 'review' | 'refund') => (
    <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
      <Button size="small" color="inherit" onClick={() => setOpen(record)}>Details</Button>
      {manager && <Button size="small" onClick={() => setActing({ record, kind })}>{kind === 'review' ? 'Review' : 'Refund'}</Button>}
    </Stack>
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Payment claims to review and refund." />
      {!manager && <ReadOnlyNote />}
      <Queue title="To review" module="failed-payments" status="open" columns={COLUMNS} empty="No failed payment is waiting." tick={tick}
        action={(record) => actions(record, 'review')} />
      <Queue title="Approved, to refund" module="failed-payments" status="approved" columns={COLUMNS} empty="Nothing approved is waiting for a refund." tick={tick}
        action={(record) => actions(record, 'refund')} />
      <Log module="failed-payments" title="All failed payments" />
      {open && <CaseDrawer record={open} manager={manager} onClose={() => setOpen(null)} onAct={(kind) => setActing({ record: open, kind })} onChange={() => setTick((t) => t + 1)} onVerified={() => { setOpen(null); notifySuccess('Recorded.'); setTick((t) => t + 1); }} />}
      {acting && (
        <FailedDialog
          record={acting.record}
          kind={acting.kind}
          onClose={() => setActing(null)}
          onDone={() => {
            setActing(null);
            setOpen(null);
            setTick((t) => t + 1);
          }}
        />
      )}
    </Stack>
  );
}

function CaseDrawer({ record: r, manager, onClose, onAct, onChange, onVerified }: Readonly<{ record: PortalRecord; manager: boolean; onClose: () => void; onAct: (kind: 'review' | 'refund') => void; onChange: () => void; onVerified: () => void }>) {
  const { org } = usePortal();
  const [payment, setPayment] = useState(false);
  const [verifying, setVerifying] = useState(false);
  const evidence = useApi<Evidence>(evidencePath(org.slug, r.id));
  const v = r.values;
  const open = str(v.status) === 'open';
  const proof = Array.isArray(v.evidence) ? (v.evidence as FileValue[]) : [];
  const next = open ? 'review' : 'refund';
  return (
    <DetailDrawer
      open onClose={onClose} title={str(v.customer)} subtitle={formatMoney(num(v.amount))} actions={<Status value={v.status} />}
      footer={(
        <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
          {manager && <Button size="small" variant="contained" color="inherit" onClick={() => onAct(next)}>{next === 'review' ? 'Review' : 'Refund'}</Button>}
          {manager && open && <Button size="small" color="inherit" onClick={() => setVerifying(true)}>Record what the bank says</Button>}
          {manager && open && str(v.payment) && <Button size="small" color="inherit" onClick={() => void attempt(() => askGateway(org.slug, 'failed-payments', r.id), 'The gateway is asked. Its answer shows here by itself.', onChange)}>Ask the gateway</Button>}
          {str(v.payment) && <Button size="small" color="inherit" onClick={() => setPayment(true)}>Open the payment</Button>}
        </Stack>
      )}
    >
      <KeyValues items={[
        ['Email', str(v.customerEmail)], ['Ticket', str(v.ticketNo)], ['Gateway error', str(v.error)], ['Attempts', num(v.attempts)], ['Bank says', CHECKS[str(v.verification)] ?? 'Not checked'],
        ['Refundable', str(v.mode) === 'not-refundable' ? 'No' : 'Yes'], ['Refund reference', str(v.refundReference)],
      ]} />
      <PanelSection title="Proof from the customer">
        <FileLinks files={proof} empty="The customer sent no file." />
        {manager && proof.length > 0 && <ProofReader id={r.id} />}
      </PanelSection>
      <PanelSection title="What your own books say">
        <Loaded from={evidence}>{(e) => <Books evidence={e} />}</Loaded>
      </PanelSection>
      <PanelSection title="What happened"><Trail steps={storyOf(r)} /></PanelSection>
      {verifying && <VerifyDialog record={r} suggested={evidence.data?.suggested ?? 'not-captured'} onClose={() => setVerifying(false)} onDone={onVerified} />}
      {payment && <PaymentDrawer id={str(v.payment)} onClose={() => setPayment(false)} onChange={onChange} />}
    </DetailDrawer>
  );
}

/** Is the claimed money here after all? The payment the case names, and others of the same customer and amount. */
function Books({ evidence: e }: Readonly<{ evidence: Evidence }>) {
  return (
    <Stack spacing={1}>
      <Box>It looks like: <StatusChip label={CHECKS[e.suggested]!} tone={e.suggested === 'captured' ? 'warn' : 'neutral'} /></Box>
      {e.linked && <Box>{`Its payment ${e.linked.reference}: `}<Status value={e.linked.status} /></Box>}
      <Rows
        label="Payments that could be it" rows={e.same} keyOf={(p) => p.id} empty="No other payment of this customer has this amount."
        columns={[{ label: 'Payment', value: (p) => p.reference || '—' }, { label: 'Day', value: (p) => formatDate(p.day) }, { label: 'Status', value: (p) => <Status value={p.status} /> }, { label: 'Amount', value: (p) => formatMoney(p.total), align: 'right' }]}
      />
    </Stack>
  );
}

const FOUND = ['captured', 'not-captured', 'reversed-by-bank'].map((value) => ({ value, label: CHECKS[value]! }));
const VERIFY = y.object({ verification: y.string().required(), note: words('Say where you looked.') });

function VerifyDialog({ record, suggested, onClose, onDone }: Readonly<{ record: PortalRecord; suggested: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(VERIFY, {
    defaultValues: { verification: suggested, note: '' },
    onSubmit: async (values) => {
      await verifyFailed(org.slug, record.id, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`What the bank says about ${str(record.values.customer)}`} description="Look the payment up at your bank or gateway, then write down what you found." submitLabel="Record" onClose={onClose}>
      <FormSelect name="verification" label="Found" options={FOUND} />
      <FormText name="note" label="Where you looked" multiline minRows={2} />
    </FormDialog>
  );
}

export function FailedDialog({ kind, ...props }: StepProps & Readonly<{ kind: 'review' | 'refund' }>) {
  return kind === 'review' ? <ReviewDialog {...props} /> : <RefundDialog {...props} />;
}

type StepProps = Readonly<{ record: PortalRecord; onClose: () => void; onDone: () => void }>;

function ReviewDialog({ record, onClose, onDone }: StepProps) {
  const { org } = usePortal();
  const refundable = str(record.values.mode) !== 'not-refundable';
  const form = useSchemaForm(failedReviewSchema(refundable), {
    defaultValues: { decision: 'approved', note: '' },
    onSubmit: async (values) => {
      await reviewFailed(org.slug, record.id, values);
      onDone();
    },
  });
  const approve = form.watch('decision') === 'approved';
  return (
    <FormDialog form={form} title={`Review the claim of ${str(record.values.customer)}`} description={formatMoney(num(record.values.amount))} submitLabel={approve ? 'Approve' : 'Reject'} danger={!approve} onClose={onClose}>
      <FormSelect name="decision" label="Decision" options={DECISIONS} hint={refundable ? undefined : 'Not refundable: approving closes the case.'} />
      <FormText name="note" label="Note to the customer" multiline minRows={2} />
    </FormDialog>
  );
}

function RefundDialog({ record, onClose, onDone }: StepProps) {
  const { org } = usePortal();
  const form = useSchemaForm(failedRefundSchema, {
    defaultValues: { reference: '', note: '' },
    onSubmit: async (values) => {
      await refundFailed(org.slug, record.id, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Refund ${str(record.values.customer)}`} description={formatMoney(num(record.values.amount))} submitLabel="Mark refunded" onClose={onClose}>
      <FormText name="reference" label="Refund reference" />
      <FormText name="note" label="Reason" multiline minRows={2} />
    </FormDialog>
  );
}
