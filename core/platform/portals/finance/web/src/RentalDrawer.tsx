/** One rental: who has the item, the money, the payment it was paid with, the refunds that give its money back, its photos and what happened. */
import { DetailDrawer, formatDate, formatDateTime, formatMoney, FormDialog, FormFile, FormRecordInput, FormText, KeyValues, PanelSection, useApi, usePortal, useSchemaForm, type FileValue, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num, str } from './api.ts';
import { attempt, Empty, FileLinks, Loaded, Status, useManager, WriteButton } from './common.tsx';
import { addRentalPhotos, emailRentalTerms, payRentalWith, refundRental, rentalPath, type RentalDetail } from './desk.ts';
import { Row } from './Invoices.tsx';
import { PaymentDrawer } from './PaymentDetail.tsx';
import { RefundDrawer } from './Refunds.tsx';
import { CloseDialog } from './Rentals.tsx';
import { rentalPaymentSchema, rentalPhotosSchema } from './schemas.ts';
import { Trail } from './Trail.tsx';

type Done = Readonly<{ rental: PortalRecord; onClose: () => void; onDone: () => void }>;
type Open = 'close' | 'photos' | 'payment' | 'paid' | PortalRecord | null;

export function RentalDrawer({ id, onClose, onChange }: Readonly<{ id: string; onClose: () => void; onChange: () => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const loaded = useApi<RentalDetail>(rentalPath(org.slug, id));
  const [open, setOpen] = useState<Open>(null);
  const changed = () => {
    loaded.reload();
    onChange();
  };
  const done = () => {
    setOpen(null);
    changed();
  };
  const close = () => setOpen(null);
  const d = loaded.data;
  const v = d?.record.values ?? {};
  const booked = str(v.status) === 'booked';
  // A dropped refund gave its money back to the payment, so the rental owes it again.
  const refunding = d?.refunds.some((r) => str(r.values.status) !== 'dropped');
  const owes = !booked && (num(v.refundDue) ?? 0) > 0 && !refunding;
  return (
    <>
      <DetailDrawer
        open onClose={onClose} title={str(v.item) || 'Rental'} subtitle={str(v.renter)} actions={d && <Status value={v.status} />}
        footer={d && (
          <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
            {manager && booked && <Button size="small" variant="contained" color="inherit" onClick={() => setOpen('close')}>Close rental</Button>}
            {manager && owes && <Button size="small" variant="contained" color="inherit" onClick={() => void attempt(() => refundRental(org.slug, id), 'The refund is asked for.', changed)}>Give the money back</Button>}
            <WriteButton onClick={() => setOpen('photos')}>Add photos</WriteButton>
            {manager && !refunding && <Button size="small" color="inherit" onClick={() => setOpen('payment')}>{d.payment ? 'Change the payment' : 'Choose the payment'}</Button>}
            {manager && str(v.renterEmail) && <Button size="small" color="inherit" onClick={() => void attempt(() => emailRentalTerms(org.slug, id), 'The terms are on their way.', changed)}>Email the terms</Button>}
          </Stack>
        )}
      >
        <Loaded from={loaded}>{(detail) => <RentalBody detail={detail} owes={owes} onPayment={() => setOpen('paid')} onRefund={setOpen} />}</Loaded>
      </DetailDrawer>
      {d && open === 'close' && <CloseDialog rental={d.record} onClose={close} onDone={done} />}
      {d && open === 'photos' && <PhotosDialog rental={d.record} onClose={close} onDone={done} />}
      {d && open === 'payment' && <PaymentDialog rental={d.record} payment={d.payment} onClose={close} onDone={done} />}
      {open === 'paid' && <PaymentDrawer id={d!.payment!.id} onClose={close} onChange={changed} />}
      {open && typeof open === 'object' && <RefundDrawer refund={open} onClose={close} onChange={changed} />}
    </>
  );
}

function RentalBody({ detail: d, owes, onPayment, onRefund }: Readonly<{ detail: RentalDetail; owes: boolean; onPayment: () => void; onRefund: (r: PortalRecord) => void }>) {
  const v = d.record.values;
  const money = (key: string) => (num(v[key]) === null ? '' : formatMoney(num(v[key])));
  const person = (name: string, email: string) => [str(v[name]), str(v[email])].filter(Boolean).join(', ');
  return (
    <>
      {d.releasesOn && <Alert severity="info" sx={{ mb: 2 }}>{`Nobody closes it? Then it counts as returned in good shape on ${formatDate(d.releasesOn)}. Close it before that when something is damaged.`}</Alert>}
      {v.autoClosed === true && <Alert severity="info" sx={{ mb: 2 }}>Nobody closed it in time, so it counts as returned in good shape.</Alert>}
      {owes && <Alert severity="warning" sx={{ mb: 2 }}>The renter did not get their money back: no refund is under way.</Alert>}
      <KeyValues items={[
        ['Renter', person('renter', 'renterEmail')], ['Item owner', person('owner', 'ownerEmail')], ['From', formatDate(str(v.startDate))], ['To', str(v.endDate) && formatDate(str(v.endDate))],
        ['Handed over', str(v.pickUpAt) && formatDateTime(str(v.pickUpAt))], ['Closed', str(v.closedAt) && formatDateTime(str(v.closedAt))], ['Notes', str(v.notes)],
      ]} />
      <PanelSection title="The money">
        <KeyValues items={[
          ['Rent', money('rentAmount')], ['Deposit', money('depositAmount')], ['Damage claim', money('damageClaim')], ['Back to the renter', money('refundDue')],
          ['Owner’s share', money('ownerAmount')], ['Commission', money('commissionAmount')], ['Paid back', money('refundedAmount')],
        ]} />
      </PanelSection>
      <PanelSection title="Paid with">
        {d.payment
          ? <Row title={`${str(d.payment.values.reference)} · ${formatMoney(num(d.payment.values.total))}`} note={str(d.payment.values.method)}><Button size="small" onClick={onPayment}>Open the payment</Button></Row>
          : <Empty>No payment chosen. Its deposit goes back by hand.</Empty>}
      </PanelSection>
      <PanelSection title="Refunds">
        {d.refunds.length === 0 ? <Empty>No refund.</Empty> : d.refunds.map((r) => (
          <Row key={r.id} title={`${str(r.values.reference)} · ${formatMoney(num(r.values.amount))}`} note={str(r.values.error) || (str(r.values.mode) === 'to-source' ? 'Back the way it was paid' : 'By hand')}>
            <Status value={r.values.status} />
            <Button size="small" aria-label={`Open ${str(r.values.reference)}`} onClick={() => onRefund(r)}>Open</Button>
          </Row>
        ))}
      </PanelSection>
      <PanelSection title="Photos and papers"><FileLinks files={(v.proof ?? []) as FileValue[]} empty="None yet. A photo before and after settles most questions." /></PanelSection>
      {d.terms && <PanelSection title="Terms"><Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{d.terms}</Typography></PanelSection>}
      <PanelSection title="What happened"><Trail steps={d.story} /></PanelSection>
    </>
  );
}

function PhotosDialog({ rental, onClose, onDone }: Done) {
  const { org } = usePortal();
  const form = useSchemaForm(rentalPhotosSchema, {
    defaultValues: { files: [], note: '' },
    onSubmit: async (values) => {
      await addRentalPhotos(org.slug, rental.id, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Photos of ${str(rental.values.item)}`} description="They stay with the rental: a claim may rest on them." submitLabel="Add" onClose={onClose}>
      <FormFile name="files" label="Photos or papers" accept={['image/*', 'application/pdf']} maxSizeMb={10} multiple hint="Pictures or PDFs, 10 MB each." />
      <FormText name="note" label="What they show" multiline minRows={2} />
    </FormDialog>
  );
}

function PaymentDialog({ rental, payment, onClose, onDone }: Done & Readonly<{ payment: PortalRecord | null }>) {
  const { org, definition } = usePortal();
  const field = definition.modules.find((m) => m.id === 'rentals')!.fields.find((f) => f.key === 'payment')!;
  const form = useSchemaForm(rentalPaymentSchema, {
    defaultValues: { payment: payment?.id ?? '' },
    onSubmit: async (values) => {
      await payRentalWith(org.slug, rental.id, values.payment);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`How ${str(rental.values.item)} was paid`} submitLabel="Save" onClose={onClose}>
      <FormRecordInput field={field} module="rentals" link={payment ? { id: payment.id, title: str(payment.values.reference), deleted: false } : undefined} />
    </FormDialog>
  );
}
