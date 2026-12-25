/** Refunds a cashier asked for, for a manager to answer with their PIN, and those on their way to an online payment. */
import {
  dateTimeText, FormDialog, FormText, listQuery, moduleApi, notifySuccess, rules, StatusChip, useApi, useChoices, usePolling, usePortal, useSchemaForm, withQuery, y,
  type InferType, type PortalRecord, type RecordPage, type Tone,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Line, Lines, Loaded, money, named, Page, send, useDesk } from './common.tsx';
import { manager, ManagerFields } from './Dialogs.tsx';

export const answerSchema = y.object({ note: rules.text(300), ...manager });

const TONE: Readonly<Record<string, Tone>> = { waiting: 'warn', processing: 'info', done: 'good', failed: 'bad', declined: 'neutral' };

function AnswerDialog({ ask, yes, onClose, done }: Readonly<{ ask: PortalRecord; yes: boolean; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const form = useSchemaForm(answerSchema, {
    defaultValues: { note: '', staff: '', pin: '' },
    onSubmit: async ({ note, ...approval }: InferType<typeof answerSchema>) => {
      await send('POST', desk.url(`refund-requests/${ask.id}/${yes ? 'approve' : 'decline'}`), { note, approval });
      notifySuccess(yes ? 'Approved. The money goes back.' : 'Declined.');
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title={yes ? `Give ${money(Number(ask.values.amount))} back` : 'Decline the refund'} submitLabel={yes ? 'Approve' : 'Decline'} danger={!yes} onClose={onClose}>
      <FormText name="note" label="Note" />
      <ManagerFields />
    </FormDialog>
  );
}

export function RefundRequests({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [answering, setAnswering] = useState<{ ask: PortalRecord; yes: boolean } | null>(null);
  const reasons = useChoices('refund-requests', 'reason').options;
  const methods = useChoices('refund-requests', 'method').options;
  const states = useChoices('refund-requests', 'status').options;
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'refund-requests'), listQuery({ filters: {}, pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  usePolling(list.reload, { intervalMs: 15_000 });
  const line = (r: PortalRecord) => {
    const v = r.values;
    const status = String(v.status);
    return (
      <Line
        key={r.id} main={`${String(v.bill)} · ${money(Number(v.amount))}${v.items ? ` · ${String(v.items)}` : ''}`}
        detail={[named(reasons, String(v.reason)), v.note, named(methods, String(v.method)), v.askedBy, dateTimeText(new Date(String(v.askedAt))), v.answeredBy && `answered by ${String(v.answeredBy)}`, v.answer].filter(Boolean).join(' · ')}
        end={status === 'waiting'
          ? <><Button variant="contained" onClick={() => setAnswering({ ask: r, yes: true })}>Approve</Button><Button color="error" onClick={() => setAnswering({ ask: r, yes: false })}>Decline</Button></>
          : <StatusChip label={named(states, status)} tone={TONE[status]} />}
      />
    );
  };
  return (
    <Page title={title} description="A cashier asks for a refund on the bill; a manager answers here with their PIN.">
      <Loaded state={list}>
        {({ items }) => (
          <>
            <Lines title="Waiting for a manager" empty="Nothing is waiting.">{items.filter((r) => r.values.status === 'waiting').map(line)}</Lines>
            <Lines title="Answered" empty="Nothing was answered yet.">{items.filter((r) => r.values.status !== 'waiting').map(line)}</Lines>
          </>
        )}
      </Loaded>
      {answering && <AnswerDialog ask={answering.ask} yes={answering.yes} onClose={() => setAnswering(null)} done={list.reload} />}
    </Page>
  );
}
