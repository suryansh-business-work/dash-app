import { FormDialog, FormRadio, FormText, KeyValues, type PortalRecord, type RecordPage, SectionHeader, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import { useState } from 'react';
import { decideRequest, listPath, num, str } from './api.ts';
import { Empty, Loading, Problem, Rows, usd, useIsAdmin, when, type Col, DECIMAL } from './common.tsx';
import { RequestDialog } from './Limits.tsx';
import { RequestStatus } from './requestParts.tsx';
import { decisionSchema } from './schemas.ts';

/** Give (for this period, or by raising the limit for good) or decline, with a note. */
function AnswerDialog({ request, onDone, onClose }: Readonly<{ request: PortalRecord; onDone: (stillStopped: boolean) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const v = request.values;
  const form = useSchemaForm(decisionSchema, {
    defaultValues: { answer: 'give', amountUsd: num(v.requestedUsd), mode: 'this-period', note: '' },
    onSubmit: async ({ answer, ...body }) => onDone((await decideRequest(org.slug, request.id, { approve: answer === 'give', ...body })).stillStopped),
  });
  const give = form.watch('answer') === 'give';
  return (
    <FormDialog title={`Request from ${str(v.requestedBy)}`} submitLabel={give ? 'Give' : 'Decline'} onClose={onClose} form={form}>
      <KeyValues
        items={[
          ['Asked for', usd(num(v.requestedUsd))],
          ['Limit when asked', num(v.limitUsd) === null ? 'No limit' : usd(num(v.limitUsd))],
          ['Used when asked', usd(num(v.usedUsd))],
          ['For', str(v.scope) === 'person' ? str(v.target) : `${str(v.scope)} ${str(v.target)}`],
          ['Why', str(v.reason)],
        ]}
      />
      <FormRadio name="answer" label="Answer" row options={[{ value: 'give', label: 'Give' }, { value: 'decline', label: 'Decline' }]} />
      {give && (
        <>
          <FormText name="amountUsd" label="USD to give" slotProps={DECIMAL} />
          <FormRadio name="mode" label="How long" options={[{ value: 'this-period', label: 'Extra for this period only' }, { value: 'always', label: 'Raise the limit for every period' }]} />
        </>
      )}
      <FormText name="note" label={give ? 'Note (optional)' : 'Why you decline'} multiline minRows={2} />
    </FormDialog>
  );
}

/** Requests for more AI usage: admins answer them; members see their own and ask. */
export function Requests({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const [filter, setFilter] = useState<'pending' | 'all'>('pending');
  const [answering, setAnswering] = useState<PortalRecord | null>(null);
  const [asking, setAsking] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const { data, error, reload } = useApi<RecordPage>(listPath(org.slug, 'limit-requests'));
  const items = (data?.items ?? []).filter((r) => !admin || filter === 'all' || r.values.status === 'pending');
  const answer = ({ values: v }: PortalRecord) => [
    v.status === 'approved' && `${usd(num(v.grantedUsd))} ${v.grantMode === 'always' ? 'every period' : 'this period'}`,
    str(v.decisionNote),
  ].filter(Boolean).join(' ');
  const cols: Col<PortalRecord>[] = [
    { head: 'Asked for', num: true, cell: (r) => usd(num(r.values.requestedUsd)) },
    { head: 'Why', maxWidth: 320, cell: (r) => str(r.values.reason) },
    { head: 'Sent', cell: (r) => when(r.createdAt) },
    { head: 'Status', cell: (r) => <RequestStatus value={r.values.status} /> },
    { head: 'Answer', cell: answer },
  ];
  if (admin) {
    cols.unshift({ head: 'From', cell: (r) => str(r.values.requestedBy) });
    cols.push({ head: '', num: true, cell: (r) => r.values.status === 'pending' && <Button variant="outlined" color="inherit" onClick={() => setAnswering(r)}>Answer</Button> });
  }
  const waiting = !admin && (data?.items ?? []).some((r) => r.values.status === 'pending');

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description={admin ? 'People asking for more AI usage. Give extra for this period, raise the limit, or decline with a reason.' : 'Your requests for more AI usage and their answers.'}
        actions={admin ? (
          <ToggleButtonGroup size="small" exclusive value={filter} aria-label="Show" onChange={(_, v: typeof filter | null) => v && setFilter(v)}>
            <ToggleButton value="pending">Waiting</ToggleButton>
            <ToggleButton value="all">All</ToggleButton>
          </ToggleButtonGroup>
        ) : <Button variant="contained" size="small" disabled={waiting} onClick={() => setAsking(true)}>Ask for more</Button>}
      />
      {notice && <Alert severity="warning" onClose={() => setNotice(null)}>{notice}</Alert>}
      {waiting && <Alert severity="info">You already have a request waiting for an answer.</Alert>}
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : items.length === 0 ? (
        <Empty>{admin ? (filter === 'pending' ? 'No requests are waiting.' : 'No requests yet.') : 'You have not asked for more yet.'}</Empty>
      ) : (
        <Rows label="Requests" rows={items} cols={cols} id={(r) => r.id} empty="" />
      )}
      {answering && (
        <AnswerDialog
          request={answering}
          onClose={() => setAnswering(null)}
          onDone={(stillStopped) => {
            setAnswering(null);
            setNotice(stillStopped ? 'Given, but they are still stopped by another limit (a channel, an app, or a switch-off).' : null);
            reload();
          }}
        />
      )}
      {asking && <RequestDialog onClose={() => setAsking(false)} onDone={() => { setAsking(false); reload(); }} />}
    </Stack>
  );
}
