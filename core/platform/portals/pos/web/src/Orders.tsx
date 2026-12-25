/** The food orders desk: today's numbers, guests' orders from the table QR to accept, and every order of the day. */
import {
  dateTimeText, FormDialog, FormNumber, FormSelect, FormText, listQuery, moduleApi, notifySuccess, rules, sectionPath, Stat, StatusChip, useApi, useChoices, usePolling, usePortal, useSchemaForm, useWatch, withQuery, y, type InferType, type RecordPage, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import type { Order, Today } from './api.ts';
import { Line, Lines, Loaded, money, named, Page, send, Side, useDesk, useOptions } from './common.tsx';
import { tone } from './food.ts';
import { OrderView } from './OrderView.tsx';

export const orderSchema = y.object({
  kind: y.string().required('Choose how it is served.'),
  table: y.string().default('').when('kind', { is: 'dine-in', then: (s) => s.required('Choose the table.') }),
  guestName: rules.text(80),
  guestPhone: y.string().trim().matches(/^(\+?\d[\d ()-]{6,19})?$/, 'Use a phone number like +91 98765 43210.').default(''),
  guests: y.number().typeError('Enter a number').integer('Use a whole number').min(0, 'Use 0 to 100').max(100, 'Use 0 to 100').default(0),
  address: rules.text(300).when('kind', { is: 'delivery', then: (s) => s.required('Write where it goes.') }),
  note: rules.text(300),
});

function NewOrder({ table, onClose }: Readonly<{ table: string; onClose: () => void }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const navigate = useNavigate();
  const kinds = useChoices('orders', 'kind').options;
  const tables = useOptions('tables');
  const form = useSchemaForm(orderSchema, {
    defaultValues: { kind: 'dine-in', table, guestName: '', guestPhone: '', guests: '2', address: '', note: '' },
    onSubmit: async (v: InferType<typeof orderSchema>) => {
      const made = await send<Order>('POST', desk.url('orders'), { ...v, lines: [] });
      void navigate(`${sectionPath(org.slug, 'orders')}/${made.id}`);
      onClose();
    },
  });
  const kind = useWatch({ control: form.control, name: 'kind' });
  return (
    <FormDialog form={form} title="New order" submitLabel="Open the order" onClose={onClose}>
      <FormSelect name="kind" label="Served as" options={kinds} required />
      {kind === 'dine-in' && <FormSelect name="table" label="Table" options={tables} required />}
      {kind === 'delivery' && <FormText name="address" label="Deliver to" required />}
      <MoreFields title={t('Guest and kitchen note')}>
        <Stack spacing={2}>
          <Side>
            <FormText name="guestName" label="Guest's name" />
            <FormText name="guestPhone" label="Guest's phone" hint="To tell them how the order goes" />
            <FormNumber name="guests" label="Guests" />
          </Side>
          <FormText name="note" label="Note for the kitchen" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Numbers({ today }: Readonly<{ today: Today }>) {
  return (
    <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(5, 1fr)' } }}>
      <Stat label="Orders today" value={String(today.orders)} />
      <Stat label="Open now" value={String(today.open)} />
      <Stat label="Billed" value={money(today.takings)} />
      <Stat label="Kitchen time" value={today.kitchenMinutes === null ? '–' : `${today.kitchenMinutes} min`} />
      <Stat label="Guests' rating" value={today.rating === null ? '–' : `${today.rating} of 5 (${today.rated})`} />
    </Box>
  );
}

function OrdersDesk({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const navigate = useNavigate();
  const { search } = useLocation();
  const [adding, setAdding] = useState(() => new URLSearchParams(search).get('table'));
  const kinds = useChoices('orders', 'kind').options;
  const today = useApi<Today>(desk.url('today'));
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'orders'), listQuery({ filters: {}, pageSize: 50, sort: { field: 'placedAt', dir: 'desc' } })));
  const reload = () => { today.reload(); list.reload(); };
  usePolling(reload, { intervalMs: 20_000 });
  const answer = async (id: string, what: 'accept' | 'decline') => {
    await send('POST', desk.url(`orders/${id}/${what}`));
    notifySuccess(what === 'accept' ? 'Accepted. Send it to the kitchen when ready.' : 'Declined. The guest is told.');
    reload();
  };
  const placed = (list.data?.items ?? []).filter((o) => o.values.status === 'placed');
  return (
    <Page title={title} description="Dine-in, takeaway and delivery orders. Orders from the table QR wait here to be accepted." actions={<Button variant="contained" onClick={() => setAdding('')}>New order</Button>}>
      <Loaded state={today}>{(t) => <Numbers today={t} />}</Loaded>
      <Lines title="Waiting for an answer" empty="No guest is waiting.">
        {placed.map((o) => (
          <Line
            key={o.id} main={`${String(o.values.number)} · ${String(o.values.items ?? '')}`} detail={money(Number(o.values.total))}
            end={<><Button onClick={() => void answer(o.id, 'accept')}>Accept</Button><Button color="error" onClick={() => void answer(o.id, 'decline')}>Decline</Button></>}
          />
        ))}
      </Lines>
      <Loaded state={list}>
        {(page) => (
          <Lines title="Orders" empty="No order yet.">
            {page.items.map((o) => (
              <Line
                key={o.id}
                main={<Button onClick={() => void navigate(`${sectionPath(org.slug, 'orders')}/${o.id}`)}>{String(o.values.number)}</Button>}
                detail={`${named(kinds, String(o.values.kind))} · ${dateTimeText(new Date(String(o.values.placedAt)))} · ${money(Number(o.values.total))}`}
                end={<StatusChip label={String(o.values.status)} tone={tone(String(o.values.status))} />}
              />
            ))}
          </Lines>
        )}
      </Loaded>
      {adding !== null && <NewOrder table={adding} onClose={() => setAdding(null)} />}
    </Page>
  );
}

export function Orders({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { pathname } = useLocation();
  const id = pathname.slice(sectionPath(org.slug, 'orders').length).split('/').find(Boolean);
  return id ? <OrderView key={id} id={id} /> : <OrdersDesk title={title} />;
}
