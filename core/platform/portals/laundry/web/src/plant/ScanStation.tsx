/** The scan station: a tag scanned or typed shows its piece and history; the worker says what happened to it. */
import { Card, Form, FormRadio, FormSubmit, FormText, KeyValues, notifySuccess, rules, useApi, useParam, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import type { Scanned, TagPage } from '../api.ts';
import { Choice, Loaded, moment, Page, Rows, send, Side, TagInput, useDesk, useLabels } from '../common.tsx';
import { useCatalogue } from '../TagSheet.tsx';

export const ACTS = [
  { value: 'done', label: 'Stage done' }, { value: 'rework', label: 'Send back' }, { value: 'hold', label: 'Hold' }, { value: 'resume', label: 'Resume' },
  { value: 'missing', label: 'Missing' },
];

export const scanSchema = y.object({
  act: y.string().required('Choose what happened.').oneOf(ACTS.map((a) => a.value), 'Choose what happened.'),
  note: rules.text(500),
});

function Act({ page, onMoved }: Readonly<{ page: TagPage; onMoved: () => void }>) {
  const { api } = useDesk('scan');
  const named = useLabels('items', 'stage').label;
  const item = page.item.values;
  const form = useSchemaForm(scanSchema, {
    defaultValues: { act: 'done', note: '' },
    onSubmit: async (v: InferType<typeof scanSchema>) => {
      const body = { tag: item.tag, act: v.act, stage: v.act === 'done' ? item.stage : '', note: v.note };
      const moved = await send<Scanned>('POST', api('scan'), body);
      notifySuccess(`${item.tag} moved from ${named(moved.from)} to ${named(moved.to)}.`);
      form.reset();
      onMoved();
    },
  });
  return (
    <Form form={form} label="What happened">
      <FormRadio name="act" label="What happened" options={ACTS} row />
      <FormText name="note" label="Note" />
      <FormSubmit busyLabel="Saving…">Save</FormSubmit>
    </Form>
  );
}

function Piece({ page, reload }: Readonly<{ page: TagPage; reload: () => void }>) {
  const cat = useCatalogue();
  const { go } = useDesk('scan');
  const issue = useLabels('issues', 'kind').label;
  const named = useLabels('items', 'stage').label;
  const i = page.item.values;
  return (
    <>
      <Side>
        <Card title={i.tag}>
          <KeyValues items={[
            ['Stage', <Choice key="s" value={i.stage} />], ['Garment', cat.garment(i.garment)], ['Service', cat.service(i.service)], ['Express', i.express ? 'Yes' : 'No'],
            ['Colour', i.color], ['Brand', i.brand], ['Order', <Button key="o" size="small" color="inherit" onClick={() => go(`/${i.order}`, 'orders')}>Open the order</Button>],
          ]} />
        </Card>
        <Card title="Move it"><Act page={page} onMoved={reload} /></Card>
      </Side>
      <Card title="History">
        <Rows
          label="History" empty="No moves yet." rows={page.history} id={(m) => `${m.at}${m.to}`}
          columns={[
            { label: 'When', cell: (m) => moment(m.at) }, { label: 'What', cell: (m) => m.act }, { label: 'From', cell: (m) => named(m.from) }, { label: 'To', cell: (m) => named(m.to) },
            { label: 'By', cell: (m) => m.by }, { label: 'Note', cell: (m) => m.note },
          ]}
        />
      </Card>
      <Card title="Problems">
        <Rows
          label="Problems" empty="No problem reported." rows={page.issues} id={(p) => p.id}
          columns={[{ label: 'What', cell: (p) => issue(p.values.kind) }, { label: 'Status', cell: (p) => <Choice module="issues" field="status" value={p.values.status} /> }, { label: 'Notes', cell: (p) => p.values.notes }]}
        />
      </Card>
    </>
  );
}

function Found({ tag }: Readonly<{ tag: string }>) {
  const { api } = useDesk('scan');
  const state = useApi<TagPage>(api(`tag/${encodeURIComponent(tag)}`));
  return <Loaded state={state}>{(page) => <Piece page={page} reload={state.reload} />}</Loaded>;
}

export function ScanStation({ title }: Readonly<{ title: string }>) {
  const [tag, setTag] = useParam('tag');
  return (
    <Page title={title} description="Scan or type a tag to see the piece and move it on.">
      <Card><TagInput label="Tag" button="Find" onTag={setTag} /></Card>
      {tag && <Found key={tag} tag={tag} />}
    </Page>
  );
}
