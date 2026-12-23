/** Branch transfers: count pieces out to another branch, and count them in there; what did not come is reported missing. */
import { Card, Form, FormSelect, FormSubmit, KeyValues, notifySuccess, useApi, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import ArrowBack from '@mui/icons-material/ArrowBack';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import { useState } from 'react';
import type { Received, TransferPage } from '../api.ts';
import { Choice, Loaded, moment, Page, refTitle, Rows, send, Side, TagsField, useDesk, useLabels, useOptions, useRecords } from '../common.tsx';

const tags = (most: number) => y.array(y.string().required()).min(1, 'Scan at least one piece.').max(most, `Scan at most ${most} pieces.`).required();

export const sendSchema = y.object({
  from: y.string().required('Choose the branch that sends.'),
  to: y.string().required('Choose the branch that receives.').notOneOf([y.ref('from')], 'Choose another branch.'),
  tags: tags(1000),
});
export const receiveSchema = y.object({ tags: tags(1000) });

function SendForm({ onSent }: Readonly<{ onSent: () => void }>) {
  const { api } = useDesk('transfers');
  const branches = useOptions('branches');
  const form = useSchemaForm(sendSchema, {
    defaultValues: { from: '', to: '', tags: [] as string[] },
    onSubmit: async (v: InferType<typeof sendSchema>) => {
      const sent = await send<{ values: { number: string } }>('POST', api('transfers'), v);
      notifySuccess(`Transfer ${sent.values.number} is on its way.`);
      form.reset();
      onSent();
    },
  });
  return (
    <Form form={form} label="Send pieces">
      <Side>
        <FormSelect name="from" label="From" required options={branches} />
        <FormSelect name="to" label="To" required options={branches} />
      </Side>
      <TagsField label="Scan a piece" />
      <FormSubmit busyLabel="Sending…">Send</FormSubmit>
    </Form>
  );
}

function Receive({ id, onReceived }: Readonly<{ id: string; onReceived: (missing: string[]) => void }>) {
  const { api } = useDesk('transfers');
  const form = useSchemaForm(receiveSchema, {
    defaultValues: { tags: [] as string[] },
    onSubmit: async (v: InferType<typeof receiveSchema>) => {
      const got = await send<Received>('POST', api(`transfers/${id}/receive`), v);
      notifySuccess(`${got.transfer.values.number} is received.`);
      onReceived(got.missing);
    },
  });
  return (
    <Form form={form} label="Receive">
      <TagsField label="Scan a piece that came" />
      <FormSubmit busyLabel="Receiving…">Receive</FormSubmit>
    </Form>
  );
}

function Transfer({ page, reload }: Readonly<{ page: TransferPage; reload: () => void }>) {
  const { go } = useDesk('transfers');
  const stage = useLabels('items', 'stage').label;
  const [missing, setMissing] = useState<string[]>([]);
  const t = page.transfer;
  return (
    <Page title={`Transfer ${String(t.values.number)}`} actions={<Button color="inherit" startIcon={<ArrowBack />} onClick={() => go('')}>All transfers</Button>}>
      {missing.length > 0 && <Alert severity="warning">Not received, now reported missing: {missing.join(', ')}.</Alert>}
      <Side>
        <Card title="Transfer">
          <KeyValues items={[
            ['From', refTitle(t, 'from')], ['To', refTitle(t, 'to')], ['Status', <Choice key="s" module="transfers" field="status" value={t.values.status} />],
            ['Pieces', `${String(t.values.received)} of ${String(t.values.pieces)} received`], ['Sent', moment(t.values.sentAt)], ['Received', moment(t.values.receivedAt)],
            ['Missing', String(t.values.missing ?? '')],
          ]} />
        </Card>
        {t.values.status === 'sent' && <Card title="Count them in"><Receive id={t.id} onReceived={(gone) => { setMissing(gone); reload(); }} /></Card>}
      </Side>
      <Card title="Pieces">
        <Rows label="Pieces" empty="No pieces." rows={page.pieces} id={(p) => p.id} columns={[{ label: 'Tag', cell: (p) => p.tag }, { label: 'Stage', cell: (p) => stage(p.stage) }]} />
      </Card>
    </Page>
  );
}

function TransferView({ id }: Readonly<{ id: string }>) {
  const { api } = useDesk('transfers');
  const state = useApi<TransferPage>(api(`transfers/${id}`));
  return <Loaded state={state}>{(page) => <Transfer page={page} reload={state.reload} />}</Loaded>;
}

function TransferList({ title }: Readonly<{ title: string }>) {
  const { go } = useDesk('transfers');
  const list = useRecords('transfers');
  return (
    <Page title={title} description="Pieces sent between stores and plants.">
      <Side>
        <Card title="Send pieces"><SendForm onSent={list.reload} /></Card>
        <Card title="Transfers">
          <Rows
            label="Transfers" empty="No transfers yet." rows={list.items} id={(t) => t.id} onOpen={(t) => go(`/${t.id}`)}
            columns={[
              { label: 'Number', cell: (t) => String(t.values.number) },
              { label: 'From', cell: (t) => refTitle(t, 'from') },
              { label: 'To', cell: (t) => refTitle(t, 'to') },
              { label: 'Status', cell: (t) => <Choice module="transfers" field="status" value={t.values.status} /> },
              { label: 'Pieces', cell: (t) => String(t.values.pieces), end: true },
            ]}
          />
        </Card>
      </Side>
    </Page>
  );
}

export function Transfers({ title }: Readonly<{ title: string }>) {
  const { parts } = useDesk('transfers');
  return parts[0] ? <TransferView id={parts[0]} /> : <TransferList title={title} />;
}
