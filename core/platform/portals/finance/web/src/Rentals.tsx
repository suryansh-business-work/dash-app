/**
 * Rented items: a booking closes when the item comes back (returned), comes back damaged (the claim comes out of
 * the deposit) or never went out (released), and by itself some days after its last day. Closing works out the refund,
 * the owner's share and the commission with the rental settings below. Opening a rental shows everything about it.
 */
import { formatDate, formatMoney, FormDialog, FormMoney, FormRecordInput, FormSelect, FormText, ModuleDataTable, notifySuccess, recordSchema, SectionHeader, usePortal, useSchemaForm, type Module, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useRef, useState } from 'react';
import { closeRental, num, str } from './api.ts';
import { Queue, ReadOnlyNote, useManager, WriteButton, type Column } from './common.tsx';
import { bookRental } from './desk.ts';
import { RentalDrawer } from './RentalDrawer.tsx';
import { rentalCloseSchema, rentalSettingsSchema } from './schemas.ts';
import { SettingsForm, type SettingField } from './SettingsForm.tsx';

const SETTINGS: SettingField[] = [
  { key: 'rentalsEnabled', label: 'Rentals are on', kind: 'bool', help: 'Off: nobody can book a new rental. The ones that are out go on.' },
  { key: 'rentalCommissionPct', label: 'Commission on rent (%)', kind: 'number' },
  { key: 'rentalCutoffHours', label: 'Booking cutoff (hours before start)', kind: 'number', help: 'After this a member cannot book any more. An owner or admin still can, and the rental says so.' },
  { key: 'rentalAutoReleaseDays', label: 'Release deposits automatically after (days)', kind: 'number', help: 'A rental nobody closed counts as returned in good shape this many days after its last day. Close a damaged one before that.' },
  { key: 'rentRefundableOnCancel', label: 'Refund the rent when a booking is cancelled', kind: 'bool' },
  { key: 'depositRefundable', label: 'Deposits are refundable', kind: 'bool' },
  { key: 'rentalTerms', label: 'Rental terms', kind: 'longtext' },
];

const COLUMNS: Column[] = [
  { label: 'Item', value: (r) => str(r.values.item) },
  { label: 'Renter', value: (r) => str(r.values.renter) || '—' },
  { label: 'From', value: (r) => formatDate(str(r.values.startDate)) },
  { label: 'To', value: (r) => formatDate(str(r.values.endDate)) },
  { label: 'Rent', value: (r) => formatMoney(num(r.values.rentAmount)), align: 'right' },
  { label: 'Deposit', value: (r) => formatMoney(num(r.values.depositAmount) ?? 0), align: 'right' },
];

export function Rentals({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'rentals')!;
  const manager = useManager();
  const [booking, setBooking] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const refetch = useRef<(() => void) | null>(null);
  const changed = () => {
    setTick((t) => t + 1);
    refetch.current!();
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Items out on rent, closing them, and the rental rules." actions={<WriteButton variant="contained" onClick={() => setBooking(true)}>New rental</WriteButton>} />
      {!manager && <ReadOnlyNote />}
      <Queue title="Out on rent" module="rentals" status="booked" columns={COLUMNS} empty="No item is out on rent." tick={tick}
        action={(r) => <Button size="small" onClick={() => setOpen(r.id)}>Open</Button>} />
      <ModuleDataTable module={module} tableId="finance.rentals" refetchRef={refetch} rowLabel={(r) => str(r.values.item)} onRowClick={(r) => setOpen(r.id)} emptyText="No rental yet." />
      <SettingsForm title="Rental settings" fields={SETTINGS} schema={rentalSettingsSchema} />
      {booking && <BookDialog onClose={() => setBooking(false)} onDone={(r) => { setBooking(false); notifySuccess('The rental is booked.'); changed(); setOpen(r.id); }} />}
      {open && <RentalDrawer key={open} id={open} onClose={() => setOpen(null)} onChange={changed} />}
    </Stack>
  );
}

type Done = Readonly<{ onClose: () => void; onDone: () => void }>;
const ASKED = ['item', 'renter', 'renterEmail', 'owner', 'ownerEmail', 'startDate', 'endDate', 'pickUpAt', 'rentAmount', 'depositAmount', 'payment', 'notes'];

/** What the renter is asked for a thing of the rental desk; its name and owner are known, and its price when none is typed. */
const OF_THING = ['quantity', 'renter', 'renterEmail', 'startDate', 'endDate', 'pickUpAt', 'rentAmount', 'depositAmount', 'payment', 'notes'];

function asked(module: Module, thing?: PortalRecord): Module['fields'] {
  const keys = thing ? OF_THING : ASKED;
  // A rental without its first day cannot be held to the cutoff.
  return module.fields.filter((f) => keys.includes(f.key)).map((f) => {
    if (f.key === 'startDate') return { ...f, required: true };
    return thing && f.key.endsWith('Amount') ? { ...f, required: false, help: 'Leave empty for its own price.' } : f;
  });
}

/** What a new rental needs; the rest is worked out when it closes. With a `thing`, a rental of that one. */
export function BookDialog({ thing, onClose, onDone }: Readonly<{ thing?: PortalRecord; onClose: () => void; onDone: (r: PortalRecord) => void }>) {
  const { org, definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'rentals')!;
  const fields = asked(module, thing);
  const form = useSchemaForm(recordSchema(fields), {
    defaultValues: Object.fromEntries(fields.map((f) => [f.key, f.key === 'quantity' ? 1 : ''])),
    onSubmit: async (values) => {
      const made = await bookRental(org.slug, thing ? { ...values, thing: thing.id } : values);
      onDone(made);
    },
  });
  const grid = (shown: Module['fields']) => (
    <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } }}>
      {shown.map((f) => <Box key={f.key} sx={{ minWidth: 0, gridColumn: f.key === 'notes' ? '1 / -1' : undefined }}><FormRecordInput field={f} module={module.id} /></Box>)}
    </Box>
  );
  const first = (f: Module['fields'][number]) => f.required || ['quantity', 'renter', 'endDate'].includes(f.key);
  const optional = fields.filter((f) => !first(f));
  return (
    <FormDialog form={form} title={thing ? `Rent out ${str(thing.values.name)}` : 'New rental'} submitLabel="Book" maxWidth="md" onClose={onClose}>
      {grid(fields.filter(first))}
      {optional.length > 0 && <MoreFields title={t('More options')}>{grid(optional)}</MoreFields>}
    </FormDialog>
  );
}

const OUTCOMES = [{ value: 'returned', label: 'Returned in good shape' }, { value: 'damaged', label: 'Returned damaged' }, { value: 'released', label: 'Never went out (cancelled)' }];

export function CloseDialog({ rental, onClose, onDone }: Done & Readonly<{ rental: PortalRecord }>) {
  const { org } = usePortal();
  const deposit = num(rental.values.depositAmount) ?? 0;
  const form = useSchemaForm(rentalCloseSchema, {
    defaultValues: { outcome: 'returned', damageClaim: '', notes: '' },
    onSubmit: async (values) => {
      await closeRental(org.slug, rental.id, { ...values, damageClaim: values.damageClaim ?? 0 });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Close the rental of ${str(rental.values.item)}`} description={`Rent ${formatMoney(num(rental.values.rentAmount))}, deposit ${formatMoney(deposit)}. What the renter gets back is asked for at once, and they are told.`} submitLabel="Close rental" onClose={onClose}>
      <FormSelect name="outcome" label="What happened" options={OUTCOMES} />
      {form.watch('outcome') === 'damaged' && <FormMoney name="damageClaim" label="Damage claim" hint={`Comes out of the deposit (at most ${formatMoney(deposit)}).`} />}
      <FormText name="notes" label="Notes" multiline minRows={2} />
    </FormDialog>
  );
}
