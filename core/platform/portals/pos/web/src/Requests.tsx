/** Calls and tasks: guests calling from the table QR, and the staff's own tasks such as tables to clear. */
import {
  dateTimeText, FormDialog, FormSelect, FormText, listQuery, moduleApi, rules, StatusChip, useApi, useChoices, usePolling, usePortal, useSchemaForm, withQuery, y,
  type InferType, type RecordPage,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Line, Lines, Loaded, named, Page, send, useDesk, useOptions } from './common.tsx';

export const taskSchema = y.object({
  table: y.string().required('Choose the table.'),
  kind: y.string().required('Choose what is needed.'),
  note: rules.text(200),
});

function NewTask({ onClose, done }: Readonly<{ onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const tables = useOptions('tables');
  const kinds = useChoices('requests', 'kind').options;
  const form = useSchemaForm(taskSchema, {
    defaultValues: { table: '', kind: 'clear', note: '' },
    onSubmit: async (v: InferType<typeof taskSchema>) => {
      await send('POST', desk.url('requests'), v);
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="New task" submitLabel="Add" onClose={onClose}>
      <FormSelect name="table" label="Table" options={tables} required />
      <FormSelect name="kind" label="What is needed" options={kinds} required />
      <FormText name="note" label="Note" />
    </FormDialog>
  );
}

export function Requests({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const [adding, setAdding] = useState(false);
  const tables = useOptions('tables');
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'requests'), listQuery({ filters: {}, pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  usePolling(list.reload, { intervalMs: 15_000 });
  const done = async (id: string) => {
    await send('POST', desk.url(`requests/${id}/done`));
    list.reload();
  };
  const items = list.data?.items ?? [];
  const line = (r: RecordPage['items'][number]) => (
    <Line
      key={r.id} main={`${named(tables, String(r.values.table))} · ${String(r.values.title)}`}
      detail={[r.values.note, r.values.from, r.values.doneAt && `done ${dateTimeText(new Date(String(r.values.doneAt)))}`].filter(Boolean).join(' · ')}
      end={r.values.status === 'open' ? <Button onClick={() => void done(r.id)}>Done</Button> : <StatusChip label="done" tone="neutral" />}
    />
  );
  return (
    <Page title={title} description="Guests call from the table QR; a table to clear comes up when its bill is paid." actions={<Button onClick={() => setAdding(true)}>New task</Button>}>
      <Loaded state={list}>
        {() => (
          <>
            <Lines title="Open" empty="Nothing is waiting.">{items.filter((r) => r.values.status === 'open').map(line)}</Lines>
            <Lines title="Done" empty="Nothing is done yet.">{items.filter((r) => r.values.status !== 'open').map(line)}</Lines>
          </>
        )}
      </Loaded>
      {adding && <NewTask onClose={() => setAdding(false)} done={list.reload} />}
    </Page>
  );
}
