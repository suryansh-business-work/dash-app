import {
  canManage, Card, errorMessage, Form, FormDate, FormDialog, FormSelect, FormSubmit, FormSwitch, FormText, notifyError, notifySuccess, request, rules, ScrollBox, SectionHeader, UrlTabs, useApi, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type CountedPart, type DataPart, type StorageAnswer } from './api.ts';
import { formatBytes, inMegabytes } from './bytes.ts';
import { when } from './format.ts';
import { PageChart } from './PageChart.tsx';
import { useRight } from './rights.ts';
import { Loaded } from './Shared.tsx';

/** How full the organization's storage is, in words; null while nothing has to be said. */
export function limitLine(d: StorageAnswer): string | null {
  if (!d.limit) return null;
  const full = d.fullInDays === null ? '' : ` At this pace it is full in ${d.fullInDays === 0 ? 'less than a day' : `about ${d.fullInDays.toLocaleString()} days`}.`;
  return `${formatBytes(d.bytes)} of ${formatBytes(d.limit.bytes)} are used (${d.limit.percent}%).${full}`;
}

function Storage() {
  const { org } = usePortal();
  const state = useApi<StorageAnswer>(analyticsApi(org.slug, 'storage'));
  const [busy, setBusy] = useState(false);
  const count = async () => {
    setBusy(true);
    try {
      await request(analyticsApi(org.slug, 'storage/count'), { method: 'POST' });
      state.reload();
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Loaded state={state}>
      {(d) => {
        const limit = limitLine(d);
        const step = d.limit?.step ?? 0;
        return (
          <Stack spacing={2}>
            {limit && (
              <Alert severity={step >= 100 ? 'error' : step >= 80 ? 'warning' : 'info'}>
                {limit}
                {step >= 80 && ' Nothing is deleted or refused by itself: keep events for fewer days under Tracking setup, or delete a part that you no longer need.'}
                <Typography variant="caption" component="p">{`Limit set by DashApp: ${d.limit!.reason}`}</Typography>
              </Alert>
            )}
            <Card title="What is stored" action={<Button variant="outlined" color="inherit" disabled={busy} onClick={() => void count()}>{busy ? 'Counting…' : 'Count again'}</Button>}>
              <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>
                {d.countedAt
                  ? `${formatBytes(d.bytes)} on ${when(d.countedAt)}${d.growthPerDay === null ? '' : `, growing by ${formatBytes(Math.max(d.growthPerDay, 0))} a day`}. It is counted once a day.`
                  : 'Nothing was counted yet. It is counted once a day.'}
              </Typography>
              <ScrollBox label="What is stored">
                <Table size="small" aria-label="What is stored">
                  <TableHead><TableRow><TableCell>Kind</TableCell><TableCell align="right">How many</TableCell><TableCell align="right">Size</TableCell></TableRow></TableHead>
                  <TableBody>
                    {d.kinds.map((k) => (
                      <TableRow key={k.key}>
                        <TableCell>{k.label}</TableCell>
                        <TableCell align="right" sx={{ fontVariantNumeric: 'tabular-nums' }}>{k.count.toLocaleString()}</TableCell>
                        <TableCell align="right" sx={{ fontVariantNumeric: 'tabular-nums', whiteSpace: 'nowrap' }}>{formatBytes(k.bytes)}</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                </Table>
              </ScrollBox>
            </Card>
            {d.days.length > 1 && <PageChart title="Stored over time (MB)" labels={d.days.map((x) => x.day)} series={[{ key: 'bytes', label: 'Stored', data: d.days.map((x) => inMegabytes(x.bytes)) }]} />}
          </Stack>
        );
      }}
    </Loaded>
  );
}

const partSchema = y.object({
  from: y.string().defined(),
  to: y.string().defined().test('order', 'The last day is before the first.', (to, { parent }) => !to || !parent.from || to >= parent.from),
  source: y.string().defined(),
  events: y.boolean().defined(),
  visits: y.boolean().defined(),
}).test('something', '', (v, { createError }) => {
  if (!v.from && !v.to && !v.source) return createError({ path: 'from', message: 'Choose a first day, a last day or a source.' });
  return v.events || v.visits || createError({ path: 'events', message: 'Choose events, visits or both.' });
});

const WORD = 'DELETE';
const deleteSchema = y.object({
  reason: rules.text(300).required('Say why').min(3, 'Say why'),
  word: y.string().defined().trim().oneOf([WORD], `Type ${WORD} to go on.`),
});

const held = (c: CountedPart) => `${c.events.toLocaleString()} events and ${c.visits.toLocaleString()} visits`;

/** "1,200 events and 90 visits, from … to …" */
export function countLine(c: CountedPart): string {
  if (!c.first || !c.last) return 'There is nothing like that.';
  return `${held(c)}, from ${when(c.first)} to ${when(c.last)}.`;
}

function ConfirmDelete({ part, counted, onClose, onGone }: Readonly<{ part: DataPart; counted: CountedPart; onClose: () => void; onGone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(deleteSchema, {
    defaultValues: { reason: '', word: '' },
    onSubmit: async ({ reason }) => {
      const { until, events, visits } = counted;
      const gone = await request<{ events: number; visits: number }>(analyticsApi(org.slug, 'bulk-delete'), { method: 'POST', body: { part, counted: { until, events, visits }, reason } });
      notifySuccess(`${gone.events.toLocaleString()} events and ${gone.visits.toLocaleString()} visits deleted.`);
      onGone();
    },
  });
  return (
    <FormDialog title={`Delete ${held(counted)}?`} danger submitLabel="Delete for good" busyLabel="Deleting…" form={form} onClose={onClose}>
      <Alert severity="warning">They cannot be brought back, and reports of those days change. The audit log keeps who deleted them and why.</Alert>
      <FormText name="reason" label="Why" />
      <FormText name="word" label={`Type ${WORD}`} autoComplete="off" />
    </FormDialog>
  );
}

type Sources = { sources: Array<{ id: string; name: string; events: number }> };

function DeletePart() {
  const { org } = usePortal();
  const sources = useApi<Sources>(analyticsApi(org.slug, 'stored-sources'));
  const [found, setFound] = useState<{ part: DataPart; counted: CountedPart } | null>(null);
  const [asking, setAsking] = useState(false);
  const form = useSchemaForm(partSchema, {
    defaultValues: { from: '', to: '', source: '', events: true, visits: true },
    onSubmit: async (part) => {
      setFound({ part, counted: await request<CountedPart>(analyticsApi(org.slug, 'bulk-delete/count'), { method: 'POST', body: part }) });
    },
  });
  const stale = () => setFound(null);
  const any = found !== null && found.counted.events + found.counted.visits > 0;
  return (
    <Card title="Delete a part">
      <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>
        Say which days, which website or app, or both. First it is counted; nothing goes before you confirm it. One person’s data is deleted on their own page under Users.
      </Typography>
      <Form form={form}>
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: 'repeat(3, minmax(0, 1fr))' } }}>
          <FormDate name="from" label="First day" onChange={stale} />
          <FormDate name="to" label="Last day" onChange={stale} />
          <FormSelect name="source" label="Source" none="Every source" options={(sources.data?.sources ?? []).map((s) => ({ value: s.id, label: `${s.name} (${s.events.toLocaleString()} events)` }))} onChange={stale} />
        </Box>
        <FormSwitch name="events" label="Events" />
        <FormSwitch name="visits" label="Visits" />
        <FormSubmit busyLabel="Counting…" sx={{ alignSelf: 'flex-start' }}>Count them</FormSubmit>
      </Form>
      {found && (
        <Alert severity={any ? 'warning' : 'info'} role="status" sx={{ mt: 2 }} action={any && <Button color="error" sx={{ minHeight: 44 }} onClick={() => setAsking(true)}>Delete them</Button>}>
          {countLine(found.counted)}
        </Alert>
      )}
      {found && asking && (
        <ConfirmDelete
          part={found.part} counted={found.counted} onClose={() => setAsking(false)}
          onGone={() => { setAsking(false); setFound(null); sources.reload(); }}
        />
      )}
    </Card>
  );
}

/** What the organization stores in Analytics with its limit, and deleting a part of it. */
export function StoredData({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const mayDelete = useRight('delete');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="How much your tracking data takes and how fast it grows. How long events and visits are kept is set under Tracking setup." />
      <UrlTabs
        label="Stored data"
        items={[
          { value: 'storage', label: 'Storage', content: canManage(session, org) ? <Storage /> : <Alert severity="info">Only owners and admins see what is stored.</Alert> },
          { value: 'delete', label: 'Delete a part', content: mayDelete ? <DeletePart /> : <Alert severity="info">You need access to delete tracking data. An owner or admin can give it to you for some days under Data access.</Alert> },
        ]}
      />
    </Stack>
  );
}
