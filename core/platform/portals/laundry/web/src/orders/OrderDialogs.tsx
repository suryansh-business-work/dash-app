/** What can be done to an order in a dialog: take money, change what the counter may change, cancel it. */
import {
  FormDateTime, FormDialog, FormMoney, FormSelect, FormSwitch, FormText, notifySuccess, rules, useSchemaForm, y, type InferType,
} from '@dashapp/platform-ui';
import type { OrderValues, Rec } from '../api.ts';
import { local, METHODS, money, send, useDesk, utc } from '../common.tsx';

type Props = Readonly<{ order: Rec<OrderValues>; onClose: () => void; onDone: () => void }>;

export const paySchema = y.object({
  amount: rules.money().required('Write the amount.').moreThan(0, 'Write the amount.'),
  method: y.string().required('Choose how they paid.'),
});

export function PayDialog({ order, onClose, onDone }: Props) {
  const { api } = useDesk('orders');
  const form = useSchemaForm(paySchema, {
    defaultValues: { amount: String(order.values.due), method: 'cash' },
    onSubmit: async (v: InferType<typeof paySchema>) => {
      await send('POST', api(`orders/${order.id}/pay`), v);
      notifySuccess(`${money(v.amount)} taken.`);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Take money for ${order.values.number}`} description={`Still to pay: ${money(order.values.due)}.`} submitLabel="Take money" onClose={onClose}>
      <FormMoney name="amount" label="Amount" required />
      <FormSelect name="method" label="Paid by" required options={METHODS} />
    </FormDialog>
  );
}

export const editSchema = y.object({
  express: y.boolean().required(),
  deliveryAt: y.string().default(''),
  address: rules.text(1000),
  notes: rules.text(2000),
});

export function EditDialog({ order, onClose, onDone }: Props) {
  const { api } = useDesk('orders');
  const o = order.values;
  const form = useSchemaForm(editSchema, {
    defaultValues: { express: o.express, deliveryAt: local(o.deliveryAt), address: o.address ?? '', notes: o.notes ?? '' },
    onSubmit: async (v: InferType<typeof editSchema>) => {
      await send('PUT', api(`orders/${order.id}`), { ...v, deliveryAt: utc(v.deliveryAt) || null });
      notifySuccess('Saved.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Change ${o.number}`} onClose={onClose}>
      <FormSwitch name="express" label="Express" />
      <FormDateTime name="deliveryAt" label="Deliver at" hint="Leave empty when they collect it." />
      <FormText name="address" label="Address" multiline minRows={2} />
      <FormText name="notes" label="Notes" multiline minRows={2} />
    </FormDialog>
  );
}

export const cancelSchema = y.object({ reason: rules.text(500).required('Say why.') });

export function CancelDialog({ order, onClose, onDone }: Props) {
  const { api } = useDesk('orders');
  const form = useSchemaForm(cancelSchema, {
    defaultValues: { reason: '' },
    onSubmit: async (v: InferType<typeof cancelSchema>) => {
      await send('POST', api(`orders/${order.id}/cancel`), v);
      notifySuccess(`${order.values.number} is cancelled.`);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={`Cancel ${order.values.number}`} description="Only an order with no piece in work can be cancelled." submitLabel="Cancel the order" danger onClose={onClose}>
      <FormText name="reason" label="Why" required multiline minRows={2} />
    </FormDialog>
  );
}
