/** Looking back on the messages of some days: AI's review, and the messages as a file. */
import { Card, downloadBlob, Form, formatDate, FormDate, FormSelect, FormSubmit, notifySuccess, requestFile, useApi, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { addDays, Empty, Loading, networkName, plural, Problem, today, useRun } from '../common.tsx';
import { periodSchema } from '../schemas.ts';
import { accountName, messagesFile, type FileKind, removeReview, reviewsPath, social, when, writeReview, type Accounts, type Period, type Remark, type Review } from './api.ts';

const dayOf = (ms: number) => formatDate(new Date(ms).toISOString());
/** Whole days on the viewer's clock, in milliseconds. */
const times = ({ from, to, account }: Readonly<{ from: string; to: string; account: string }>): Period => ({
  from: new Date(`${from}T00:00:00`).getTime(), to: new Date(`${to}T23:59:59.999`).getTime(), account,
});

export function Reviews() {
  const { org } = usePortal();
  const confirm = useConfirm();
  const list = useApi<{ reviews: Review[] }>(reviewsPath(org.slug));
  const accounts = useApi<Accounts>(social(org.slug, 'accounts'));
  const [busy, run] = useRun();
  const form = useSchemaForm(periodSchema, {
    defaultValues: { from: addDays(today(), -6), to: today(), account: '' },
    onSubmit: async (v) => {
      await writeReview(org.slug, times(v));
      notifySuccess('The review is ready.');
      list.reload();
    },
  });
  const download = (kind: FileKind) => form.handleSubmit((v) => run(async () => downloadBlob(await requestFile(messagesFile(org.slug, times(v), kind)), `messages-${v.from}-${v.to}.${kind}`)))();
  const remove = async (r: Review) => {
    if (await confirm({ title: 'Remove this review?', message: 'The messages stay.', confirmLabel: 'Remove', destructive: true })) await run(() => removeReview(org.slug, r.id), 'Review removed.').then(list.reload);
  };
  return (
    <Stack spacing={2}>
      <Card title="Look back">
        <Form form={form} label="Look back">
          <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))' }}>
            <FormDate name="from" label="First day" />
            <FormDate name="to" label="Last day" />
            <FormSelect name="account" label="Account" none="Every account" options={(accounts.data?.accounts ?? []).filter((a) => a.can.message).map((a) => ({ value: a.connection, label: `${accountName(a)} (${networkName(a.network)})` }))} />
          </Box>
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <FormSubmit>Review with AI</FormSubmit>
            <Button disabled={busy} onClick={() => void download('csv')}>Download the messages</Button>
            <Button disabled={busy} onClick={() => void download('txt')}>As text</Button>
            <Button disabled={busy} onClick={() => void download('json')}>As JSON</Button>
          </Stack>
        </Form>
      </Card>
      {!list.data && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {list.data?.reviews.length === 0 && <Empty>No reviews yet. Pick the days and let AI say who was missed and what people ask.</Empty>}
      {list.data?.reviews.map((r) => (
        <Card key={r.id} title={`${dayOf(r.from)} to ${dayOf(r.to)}${r.accountName ? `, ${r.accountName}` : ''}`} action={<Button color="error" disabled={busy} aria-label={`Remove the review of ${dayOf(r.from)} to ${dayOf(r.to)}`} onClick={() => void remove(r)}>Remove</Button>}>
          <Stack spacing={1.5}>
            <Typography variant="body2" color="text.secondary">
              {plural(r.messages, 'message', 'messages')} in {plural(r.chats, 'chat', 'chats')}{r.read < r.chats ? `, of which AI read the newest ${r.read}` : ''} · {when(new Date(r.createdAt).getTime())}
            </Typography>
            <Typography sx={{ whiteSpace: 'pre-wrap' }}>{r.overview}</Typography>
            <People title="Ready to buy or book" rows={r.hot} />
            <People title="Missed" rows={r.missed} />
            <People title="Complaints" rows={r.complaints} />
            <Lines title="What people ask" rows={r.questions} />
            <Lines title="Do next" rows={r.next} />
          </Stack>
        </Card>
      ))}
    </Stack>
  );
}

const Part = ({ title, children }: Readonly<{ title: string; children: ReactNode }>) => (
  <Box component="section">
    <Typography variant="subtitle2" component="h3">{title}</Typography>
    <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{children}</Box>
  </Box>
);

function People({ title, rows }: Readonly<{ title: string; rows: Remark[] }>) {
  if (rows.length === 0) return null;
  return (
    <Part title={title}>
      {rows.map((r) => (
        <li key={`${r.chat} ${r.text}`}><Link component={RouterLink} to={`?chat=${encodeURIComponent(r.chat)}`}>{r.person}</Link>: {r.text}</li>
      ))}
    </Part>
  );
}

function Lines({ title, rows }: Readonly<{ title: string; rows: string[] }>) {
  return rows.length === 0 ? null : <Part title={title}>{rows.map((r) => <li key={r}>{r}</li>)}</Part>;
}
