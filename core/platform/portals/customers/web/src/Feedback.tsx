/** Feedback: what customers say, waiting ones first, and the answer to it. */
import { act, FormDialog, FormText, Line, Lines, moment, Page, refTitle, send, UrlTabs, useDesk, useRecords, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Choice, Everything } from './common.tsx';

export const answerSchema = y.object({ reply: y.string().trim().max(1000, 'Use up to 1000 letters.').required('Write the answer.') });

function Answer({ feedback, onDone, onClose }: Readonly<{ feedback: PortalRecord; onDone: () => void; onClose: () => void }>) {
  const { api } = useDesk('feedback');
  const form = useSchemaForm(answerSchema, {
    defaultValues: { reply: '' },
    onSubmit: async (v) => {
      if (!await act(() => send('POST', api(`feedback/${feedback.id}/answer`), v), 'Answered.')) return;
      onDone();
      onClose();
    },
  });
  return (
    <FormDialog title={`Answer ${refTitle(feedback, 'customer')}`} description={String(feedback.values.comment ?? '')} submitLabel="Send the answer" form={form} onClose={onClose}>
      <FormText name="reply" label="Answer" required multiline minRows={3} />
    </FormDialog>
  );
}

function Waiting() {
  const { api } = useDesk('feedback');
  const { items, reload } = useRecords('feedback');
  const [answering, setAnswering] = useState<PortalRecord | null>(null);
  const close = async (id: string) => { if (await act(() => send('POST', api(`feedback/${id}/answer`), { reply: '' }), 'Closed.')) reload(); };
  return (
    <>
      <Lines title="Waiting for an answer" empty="Everyone has an answer.">
        {items.filter((f) => f.values.status === 'new').map((f) => (
          <Line
            key={f.id} main={`${String(f.values.rating)} of 5, ${refTitle(f, 'customer')}`} detail={[moment(f.createdAt), f.values.about, f.values.comment].filter(Boolean).join(' · ')}
            end={<>
              <Choice module="feedback" field="portal" value={f.values.portal} />
              <Button size="small" variant="contained" onClick={() => setAnswering(f)}>Answer</Button>
              <Button size="small" onClick={() => void close(f.id)}>Close without one</Button>
            </>}
          />
        ))}
      </Lines>
      {answering && <Answer feedback={answering} onDone={reload} onClose={() => setAnswering(null)} />}
    </>
  );
}

export function Feedback({ title }: Readonly<{ title: string }>) {
  return (
    <Page title={title}>
      <UrlTabs label="Feedback" items={[{ value: 'waiting', label: 'Waiting', content: <Waiting /> }, { value: 'all', label: 'All feedback', content: <Everything module="feedback" title="All feedback" /> }]} />
    </Page>
  );
}
