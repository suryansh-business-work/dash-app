/**
 * The rental desk: the things for rent with how many are out, booked ahead and free, what is out today and what is
 * late. A booking gets its pieces only when they are free on its days (the server counts), and "Mark back" closes the
 * rental like the Rented items page does.
 */
import { Card, formatDate, formatMoney, FormDialog, FormMoney, FormNumber, FormSwitch, FormText, notifySuccess, SectionHeader, StatusChip, useApi, usePortal, useSchemaForm, type PortalRecord, MoreFields, t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { num, str } from './api.ts';
import { Loaded, ReadOnlyNote, Rows, Tiles, useManager, WriteButton, type Cell } from './common.tsx';
import { rentalDeskPath, saveThing, type DeskRental, type DeskThing, type RentalDesk as Answer } from './desk.ts';
import { RentalDrawer } from './RentalDrawer.tsx';
import { BookDialog, CloseDialog } from './Rentals.tsx';
import { rentalThingSchema } from './schemas.ts';

const name = (t: DeskThing) => str(t.record.values.name);
const paused = (t: DeskThing) => t.record.values.active === false;
const sum = (list: DeskThing[], key: 'out' | 'free') => list.reduce((all, t) => all + t[key], 0);
const late = (r: DeskRental) => (r.daysLate === 1 ? '1 day' : `${r.daysLate} days`);

function State({ thing }: Readonly<{ thing: DeskThing }>) {
  if (thing.short) return <StatusChip label={`${thing.short} too few`} tone="bad" />;
  if (paused(thing)) return <StatusChip label="Not for rent" tone="neutral" />;
  return thing.free ? <StatusChip label="Free" tone="good" /> : <StatusChip label="All out" tone="warn" />;
}

const THINGS: Array<Cell<DeskThing>> = [
  { label: 'Thing', value: name },
  { label: 'Now', value: (t) => <State thing={t} /> },
  { label: 'There are', value: (t) => num(t.record.values.stock), align: 'right' },
  { label: 'Out', value: (t) => t.out, align: 'right' },
  { label: 'Free', value: (t) => t.free, align: 'right' },
  { label: 'Booked ahead', value: (t) => t.ahead, align: 'right' },
  { label: 'Rent a day', value: (t) => formatMoney(num(t.record.values.rentPerDay)), align: 'right' },
  { label: 'Deposit', value: (t) => formatMoney(num(t.record.values.deposit)), align: 'right' },
];
const OUT: Array<Cell<DeskRental>> = [
  { label: 'Item', value: (r) => str(r.record.values.item) },
  { label: 'Pieces', value: (r) => r.quantity, align: 'right' },
  { label: 'Renter', value: (r) => str(r.record.values.renter) || '—' },
  { label: 'From', value: (r) => formatDate(str(r.record.values.startDate)) },
  { label: 'Back by', value: (r) => formatDate(str(r.record.values.endDate)) },
];
const LATE: Array<Cell<DeskRental>> = [...OUT, { label: 'Late', value: (r) => <StatusChip label={late(r)} tone="bad" /> }];

type Open = { what: 'thing' | 'book'; thing?: PortalRecord } | { what: 'back'; rental: PortalRecord } | { what: 'rental'; id: string } | null;

export function RentalDesk({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const desk = useApi<Answer>(rentalDeskPath(org.slug));
  const [open, setOpen] = useState<Open>(null);
  const close = () => setOpen(null);
  const done = (said: string) => {
    close();
    notifySuccess(said);
    desk.reload();
  };
  const ofRental = ({ record }: DeskRental) => (
    <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
      <Button size="small" color="inherit" aria-label={`Open the rental of ${str(record.values.item)}`} onClick={() => setOpen({ what: 'rental', id: record.id })}>Open</Button>
      {manager && <Button size="small" onClick={() => setOpen({ what: 'back', rental: record })}>Mark back</Button>}
    </Stack>
  );
  const ofThing = (t: DeskThing) => (
    <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
      {manager && <Button size="small" color="inherit" aria-label={`Change ${name(t)}`} onClick={() => setOpen({ what: 'thing', thing: t.record })}>Change</Button>}
      {!paused(t) && <WriteButton aria-label={`Rent out ${name(t)}`} onClick={() => setOpen({ what: 'book', thing: t.record })}>Rent out</WriteButton>}
    </Stack>
  );
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What can be rented, what is out today and what should have been back." actions={manager && <Button variant="contained" size="small" onClick={() => setOpen({ what: 'thing' })}>Add a thing</Button>} />
      {!manager && <ReadOnlyNote />}
      <Loaded from={desk}>
        {(d) => (
          <>
            <Tiles items={[['Out now', sum(d.things, 'out'), 'Pieces of the things below'], ['Free now', sum(d.things, 'free')], ['Late', d.overdue.length, 'Rentals past their last day']]} />
            <Card title="Late"><Rows label="Late" rows={d.overdue} columns={LATE} keyOf={(r) => r.record.id} empty="Nothing is late." action={ofRental} /></Card>
            <Card title="Out today"><Rows label="Out today" rows={d.out} columns={OUT} keyOf={(r) => r.record.id} empty="Nothing else is out." action={ofRental} /></Card>
            <Card title="Things for rent"><Rows label="Things for rent" rows={d.things} columns={THINGS} keyOf={(t) => t.record.id} empty="Nothing is for rent yet." action={ofThing} /></Card>
          </>
        )}
      </Loaded>
      {open?.what === 'thing' && <ThingDialog thing={open.thing} onClose={close} onDone={() => done('The thing is saved.')} />}
      {open?.what === 'book' && <BookDialog thing={open.thing} onClose={close} onDone={() => done('The rental is booked.')} />}
      {open?.what === 'back' && <CloseDialog rental={open.rental} onClose={close} onDone={() => done('The rental is closed.')} />}
      {open?.what === 'rental' && <RentalDrawer id={open.id} onClose={close} onChange={desk.reload} />}
    </Stack>
  );
}

function ThingDialog({ thing, onClose, onDone }: Readonly<{ thing?: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const v = thing?.values ?? {};
  const form = useSchemaForm(rentalThingSchema, {
    defaultValues: {
      name: str(v.name), stock: num(v.stock) ?? 1, rentPerDay: num(v.rentPerDay) ?? 0, deposit: num(v.deposit) ?? 0,
      owner: str(v.owner), ownerEmail: str(v.ownerEmail), notes: str(v.notes), paused: v.active === false,
    },
    onSubmit: async (values) => {
      await saveThing(org.slug, { ...values, ...(thing && { id: thing.id, version: thing.version }) });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={thing ? `Change ${str(v.name)}` : 'Add a thing for rent'} onClose={onClose}>
      <FormText name="name" label="Name" />
      <FormNumber name="stock" label="How many there are" hint="Count those that are out too." />
      <FormMoney name="rentPerDay" label="Rent a day" hint="For one piece." />
      <FormMoney name="deposit" label="Deposit" hint="For one piece." />
      <MoreFields title={t('Who it belongs to')}>
        <Stack spacing={2}>
          <FormText name="owner" label="Owner" hint="The supplier it belongs to. Leave empty for your own." />
          <FormText name="ownerEmail" label="Owner's email" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="notes" label="Notes" multiline minRows={2} />
          <FormSwitch name="paused" label="Not for rent at the moment" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
