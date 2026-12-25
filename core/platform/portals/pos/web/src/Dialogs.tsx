/** The small forms of the counter: how a bill is paid, a manager's PIN, and the opening of a shift. */
import { FormDialog, FormMoney, FormPassword, FormSelect, FormText, rules, useApi, useSchemaForm, y, type FormOption, type InferType } from '@dashapp/platform-ui';
import type { Approval, Manager, Pay } from './api.ts';
import { money, useDesk } from './common.tsx';

const cents = (n: number) => Math.round(n * 100);

/** How a bill of `total` is paid: all of it one way, or part one way and the rest another. Cash may be more than is due. */
export const paySchema = (total: number) => y.object({
  type: y.string().required('Choose how it is paid.'),
  amount: rules.money().typeError('Enter a number').moreThan(0, 'Enter an amount above 0').required('Enter the amount')
    .test('most', 'This is more than the bill.', (v) => v == null || cents(v) <= cents(total)),
  tendered: rules.money().typeError('Enter a number').optional()
    .test('enough', 'Cash given must be at least the amount.', function enough(v) { return v == null || v === 0 || cents(v) >= cents(Number(this.parent.amount) || 0); }),
  reference: rules.text(100),
  restType: y.string().when('amount', { is: (a: number) => cents(a) < cents(total), then: (s) => s.required('Choose how the rest is paid.'), otherwise: (s) => s }),
});

export function PayDialog({ total, types, onPay, onClose }: Readonly<{ total: number; types: FormOption[]; onPay: (payments: Pay[]) => Promise<void>; onClose: () => void }>) {
  const schema = paySchema(total);
  const form = useSchemaForm(schema, {
    defaultValues: { type: types[0]?.value ?? '', amount: String(total), tendered: '', reference: '', restType: '' },
    onSubmit: async (v: InferType<typeof schema>) => {
      const first: Pay = { type: v.type, amount: v.amount, reference: v.reference };
      if (v.type === 'cash' && v.tendered) first.tendered = v.tendered;
      const rest = cents(total) - cents(v.amount);
      await onPay(rest > 0 ? [first, { type: String(v.restType), amount: rest / 100 }] : [first]);
    },
  });
  return (
    <FormDialog form={form} title="Take payment" description={`Bill of ${money(total)}`} submitLabel="Complete the sale" onClose={onClose}>
      <FormSelect name="type" label="Paid with" options={types} required />
      <FormMoney name="amount" label="Amount" required hint="Less than the bill to pay the rest another way" />
      <FormMoney name="tendered" label="Cash given" hint="For change; empty if exact" />
      <FormText name="reference" label="Card slip or UPI reference" />
      <FormSelect name="restType" label="The rest is paid with" options={types} />
    </FormDialog>
  );
}

/** Who the manager is and their PIN: part of every form that needs a manager's yes. */
export const manager = {
  staff: y.string().required('Choose the manager.'),
  pin: y.string().trim().required('Enter the PIN.').matches(/^\d{4,8}$/, 'A PIN is 4 to 8 digits.'),
};
export const approveSchema = y.object(manager);

export function ManagerFields({ label = 'Approved by' }: Readonly<{ label?: string }>) {
  const { data } = useApi<{ managers: Manager[] }>(useDesk().url('managers'));
  return (
    <>
      <FormSelect name="staff" label={label} options={(data?.managers ?? []).map((m) => ({ value: m.id, label: m.name }))} required />
      <FormPassword name="pin" label="Manager's PIN" required />
    </>
  );
}

/** A manager's yes: who they are and their PIN. */
export function ApproveDialog({ why, onApprove, onClose }: Readonly<{ why: string; onApprove: (a: Approval) => Promise<void>; onClose: () => void }>) {
  const form = useSchemaForm(approveSchema, { defaultValues: { staff: '', pin: '' }, onSubmit: async (v: InferType<typeof approveSchema>) => onApprove(v) });
  return (
    <FormDialog form={form} title="A manager is needed" description={why} submitLabel="Approve" onClose={onClose}>
      <ManagerFields label="Manager" />
    </FormDialog>
  );
}

export const openSchema = y.object({
  staff: y.string().required('Choose who is at the counter.'),
  pin: y.string().trim().required('Enter your PIN.').matches(/^\d{4,8}$/, 'A PIN is 4 to 8 digits.'),
  openingCash: rules.money().typeError('Enter a number').required('Count the cash in the drawer.'),
});

export function OpenShiftDialog({ staff, onOpen, onClose }: Readonly<{ staff: FormOption[]; onOpen: (v: InferType<typeof openSchema>) => Promise<void>; onClose: () => void }>) {
  const form = useSchemaForm(openSchema, { defaultValues: { staff: '', pin: '', openingCash: '0' }, onSubmit: async (v: InferType<typeof openSchema>) => onOpen(v) });
  return (
    <FormDialog form={form} title="Open a shift" submitLabel="Open" onClose={onClose}>
      <FormSelect name="staff" label="Cashier" options={staff} required />
      <FormPassword name="pin" label="PIN" required />
      <FormMoney name="openingCash" label="Cash in the drawer" required />
    </FormDialog>
  );
}
