/** A supplier's invoices with how they stand, and the form that sends one for an order. */
import { DownloadButton, FormDate, FormDialog, FormField, formatMoney, FormMoney, FormText, PickedFiles, Rows, rules, send, StatusChip, useSchemaForm, y, type Tone, MoreFields, t } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import type { Invoice, OrderPage } from './api.ts';

const STATUS: Readonly<Record<string, [string, Tone]>> = { submitted: ['Being checked', 'warn'], approved: ['Accepted, to be paid', 'info'], rejected: ['Not accepted', 'bad'], paid: ['Paid', 'good'] };

/** What is worth knowing next to the status. */
export const about = (i: Invoice): string => {
  if (i.status === 'rejected') return i.reason ?? '';
  return i.status === 'paid' ? [i.paidOn, i.reference].filter(Boolean).join(', ') : '';
};

export function Invoices({ api, invoices }: Readonly<{ api: string; invoices: Invoice[] }>) {
  return (
    <Rows
      label="Your invoices" empty="You sent no invoice yet." rows={invoices} id={(i) => i.id}
      columns={[
        { label: 'Invoice', cell: (i) => i.label }, { label: 'Date', cell: (i) => i.date }, { label: 'Amount', cell: (i) => formatMoney(i.amount, i.currency), end: true },
        { label: 'Status', cell: (i) => { const [label, tone] = STATUS[i.status]!; return <StatusChip label={label} tone={tone} />; } }, { label: 'More', cell: about },
        { label: 'File', cell: (i) => i.file && <DownloadButton size="small" path={`${api}/invoices/${i.id}/file`} fileName={i.file}>{i.file}</DownloadButton> },
      ]}
    />
  );
}

export const invoiceSchema = y.object({
  number: y.string().trim().required('Write the number of the invoice.').max(60), amount: rules.money().required('Write the amount.').moreThan(0, 'Write the amount.'), tax: rules.money(),
  date: rules.day().required('Enter the invoice date.'), dueOn: rules.day(), note: rules.text(2000), file: y.mixed<File>().required('Add the invoice as a file.'),
});

/** What a file holds, in base64; undefined when it cannot be read. */
const content = (file: File) => new Promise<string | undefined>((done) => {
  const reader = new FileReader();
  reader.onloadend = () => done(String(reader.result).split(',')[1]);
  reader.readAsDataURL(file);
});

export function SendInvoice({ api, order, onDone, onClose }: Readonly<{ api: string; order: OrderPage['order']; onDone: () => void; onClose: () => void }>) {
  const form = useSchemaForm(invoiceSchema, {
    defaultValues: { number: '', amount: String(order.total), tax: String(order.tax ?? ''), date: '', dueOn: '', note: '', file: undefined },
    onSubmit: async ({ file, ...v }) => {
      await send('POST', `${api}/orders/${order.id}/invoices`, { ...v, file: { name: file.name, data: await content(file) } });
      onDone();
    },
  });
  return (
    <FormDialog title={`Invoice for ${order.number}`} form={form} submitLabel="Send the invoice" onClose={onClose}>
      <FormText name="number" label="Invoice number" required hint="Each number once. One that was not accepted can be sent again." />
      <FormMoney name="amount" label="Amount with tax" required currency={order.currency} />
      <FormDate name="date" label="Invoice date" required />
      <FormField<File | undefined> name="file">
        {({ value, onChange, error }) => (
          <PickedFiles
            label="Choose the file" accept="application/pdf,image/png,image/jpeg,image/webp" hint="A PDF or a picture, at most 10 MB." problem={error}
            files={value ? [{ id: 0, name: value.name, key: value.name }] : []} onPick={([file]) => onChange(file)} onTakeOff={() => onChange(undefined)}
          />
        )}
      </FormField>
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormMoney name="tax" label="Tax in it" currency={order.currency} />
          <FormDate name="dueOn" label="Pay by" />
          <FormText name="note" label="Note" multiline />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
