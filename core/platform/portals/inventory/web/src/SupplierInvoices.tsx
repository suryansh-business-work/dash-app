/** Invoices that suppliers sent for purchase orders: what waits, and one with its file to approve or reject. */
import {
  act, Card, fileUrl, FormDialog, formatMoney, FormText, KeyValues, Loaded, moment, Page, recordApi, refTitle, Rows, send, useApi, useConfirm, useDesk, useRecords, useSchemaForm, y, type FileValue, type PortalRecord,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { cash, Choice, num, text } from './common.tsx';

const SECTION = 'supplier-invoices';

export function InvoiceRows({ label, empty, rows, onOpen }: Readonly<{ label: string; empty: string; rows: PortalRecord[]; onOpen: (invoice: PortalRecord) => void }>) {
  return (
    <Rows
      label={label} empty={empty} rows={rows} id={(i) => i.id} onOpen={onOpen}
      columns={[
        { label: 'Number', cell: (i) => text(i, 'number') }, { label: 'Supplier', cell: (i) => text(i, 'supplierName') }, { label: 'Status', cell: (i) => <Choice module={SECTION} value={i.values.status} /> },
        { label: 'Invoice date', cell: (i) => text(i, 'date') }, { label: 'Pay by', cell: (i) => text(i, 'dueOn') }, { label: 'Amount', cell: (i) => cash(i, 'amount'), end: true },
      ]}
    />
  );
}

const rejectSchema = y.object({ reason: y.string().trim().required('Say why.').max(1000) });

function Reject({ path, onDone, onClose }: Readonly<{ path: string; onDone: () => void; onClose: () => void }>) {
  const form = useSchemaForm(rejectSchema, { defaultValues: { reason: '' }, onSubmit: async (v) => { await send('POST', path, v); onDone(); } });
  return (
    <FormDialog title="Why is it not accepted?" description="The supplier gets this by email and can send the invoice again." form={form} submitLabel="Reject" danger onClose={onClose}>
      <FormText name="reason" label="Reason" required multiline />
    </FormDialog>
  );
}

function One({ invoice: i, reload }: Readonly<{ invoice: PortalRecord; reload: () => void }>) {
  const { org, api, boss, go, open } = useDesk(SECTION);
  const confirm = useConfirm();
  const [no, setNo] = useState(false);
  const file = i.values.file as FileValue | null | undefined;
  const status = text(i, 'status');
  const approve = async () => {
    const sure = await confirm({ title: `Approve ${cash(i, 'amount')}?`, message: 'Finance gets it to pay.', confirmLabel: 'Approve' });
    if (sure && await act(() => send('POST', api(`invoices/${i.id}/approve`)), 'It is approved.')) reload();
  };
  return (
    <Page
      title={text(i, 'label')} description={text(i, 'supplierName')}
      actions={
        <>
          <Button color="inherit" onClick={() => go('')}>All invoices</Button>
          <Button color="inherit" onClick={() => open('purchase-orders', `/${text(i, 'order')}`)}>Open the order</Button>
          {file && <Button color="inherit" variant="outlined" href={fileUrl(org, file.id)} target="_blank" rel="noopener">Open the file</Button>}
          {status === 'submitted' && (
            <>
              <Button color="error" disabled={!boss} onClick={() => setNo(true)}>Reject</Button>
              <Button variant="contained" disabled={!boss} onClick={() => void approve()}>Approve</Button>
            </>
          )}
        </>
      }
    >
      <Card title="The invoice" action={<Choice module={SECTION} value={status} />}>
        <KeyValues items={[
          ['Purchase order', refTitle(i, 'order')], ['Number', text(i, 'number')], ['Amount', cash(i, 'amount')], ['Tax in it', cash(i, 'tax')], ['In your currency', formatMoney(num(i, 'worth'))],
          ['Invoice date', text(i, 'date')], ['Pay by', text(i, 'dueOn')], ['Sent by', `${text(i, 'sentBy')}, ${moment(text(i, 'sentAt'))}`], ['Note of the supplier', text(i, 'note')],
          ['Decided by', text(i, 'decidedBy')], ['Why it was rejected', text(i, 'reason')], ['Paid on', text(i, 'paidOn')], ['Payment reference', text(i, 'reference')],
        ]} />
      </Card>
      {no && <Reject path={api(`invoices/${i.id}/reject`)} onDone={() => { setNo(false); reload(); }} onClose={() => setNo(false)} />}
    </Page>
  );
}

function Invoice({ id }: Readonly<{ id: string }>) {
  const { org } = useDesk(SECTION);
  const state = useApi<PortalRecord>(recordApi(org, SECTION, id));
  return <Loaded state={state}>{(invoice) => <One invoice={invoice} reload={state.reload} />}</Loaded>;
}

function List({ title }: Readonly<{ title: string }>) {
  const { go } = useDesk(SECTION);
  const { items } = useRecords(SECTION);
  return (
    <Page title={title} description="Suppliers send them from their own page. An approved one goes to Finance, which pays it.">
      <Card title={title}><InvoiceRows label={title} empty="No supplier sent an invoice yet." rows={items} onOpen={(i) => go(`/${i.id}`)} /></Card>
    </Page>
  );
}

export function Invoices({ title }: Readonly<{ title: string }>) {
  const { parts: [id] } = useDesk(SECTION);
  return id ? <Invoice key={id} id={id} /> : <List title={title} />;
}
