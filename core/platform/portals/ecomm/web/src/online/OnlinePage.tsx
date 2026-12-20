/** The Online payments section: every try to pay at the gateway and every refund through it, at `/o/:org/online`, and one of them with its history at `…/:id`. */
import { ActionButton, Card, DetailHero, DetailPage, formatDateTime, formatMoney, request, SectionHeader, StatTile, useApi, useConfirm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import type { Try } from '../api.ts';
import { act, Facts, Missing, RecordLink, Timeline, useSection, useShop } from '../common.tsx';
import { ONLINE_LABELS } from '../labels.ts';
import { Answers, Chip, Off, plain, Tiles } from '../programs/Answers.tsx';

/** `open`: pages nobody paid on yet; `review`: money that does not fit its order. */
export type Tries = { items: Try[]; total: number; open: number; review: number; refundFailed: number; on: boolean };

const TABS = { open: 'Open', paid: 'Paid', failed: 'Not paid', review: 'Needs a look', refunds: 'Refunds', 'refund-failed': 'Failed refunds' };
const KIND = { payment: 'Payment', refund: 'Refund' };
const amountOf = (t: Try) => formatMoney(t.amount, t.currency);

const COLUMNS = plain<Try>([
  { field: 'createdAt', header: 'Started', hideable: false, value: (t) => formatDateTime(t.createdAt) },
  { field: 'kind', header: 'What', value: (t) => KIND[t.kind] },
  { field: 'orderNumber', header: 'Order', render: (t) => <RecordLink section="orders" id={t.order}>{t.orderNumber}</RecordLink> },
  { field: 'name', header: 'Customer', minWidth: 140 },
  { field: 'amount', header: 'Amount', align: 'right', value: amountOf },
  { field: 'provider', header: 'Gateway' },
  { field: 'payment', header: 'Number at the gateway', minWidth: 180, value: (t) => t.refund ?? t.payment ?? '' },
  { field: 'status', header: 'Status', render: (t) => <Chip labels={ONLINE_LABELS} value={t.status} /> },
]);

function All({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const [answer, setAnswer] = useState<Tries | null>(null);
  const reload = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Every try to pay an order at the gateway, and the refunds that go back through it. The gateway itself is connected in the Integrations portal." />
      {answer && !answer.on && <Off>Shoppers cannot pay online now.</Off>}
      {answer && (
        <Tiles items={[
          { label: 'Open now', value: answer.open, hint: 'The shopper has not paid yet' }, { label: 'Needs a look', value: answer.review, hint: 'Money that does not fit its order' },
          { label: 'Failed refunds', value: answer.refundFailed, hint: 'Try them again, or send the money another way' },
        ]} />
      )}
      <Answers<Try, Tries> path="online" label="Online payments" columns={COLUMNS} tabs={TABS} onAnswer={setAnswer} reload={reload} onOpen={(t) => onOpen(t.id)}
        rowLabel={(t) => `${KIND[t.kind]} for ${t.orderNumber}`} search="Search order, name, email or the gateway’s number" empty="No online payments here." />
    </Stack>
  );
}

/** What somebody may have to do about it. */
function What({ of: t }: Readonly<{ of: Try }>) {
  if (t.status === 'review') return <Alert severity="warning">Money came in that does not fit this order, so it was not counted. Look at it in the gateway’s own dashboard, then add the payment to the order or send it back there.</Alert>;
  if (t.canRetry) return <Alert severity="warning">The money did not go back. Its amount can be given back again: try it once more, or refund the order another way.</Alert>;
  return null;
}

function View({ id }: Readonly<{ id: string }>) {
  const { api, manager } = useShop();
  const { base } = useSection('online');
  const at = `${api}/online/${encodeURIComponent(id)}`;
  const loaded = useApi<Try>(at);
  const confirm = useConfirm();
  const [changed, setChanged] = useState<Try | null>(null);
  const t = changed ?? loaded.data;
  if (!t) return <DetailPage backTo={base} backLabel="Online payments" hero={null} loading={!loaded.error} error={loaded.error} onRetry={loaded.reload} />;
  const step = (what: string, done: string) => act(async () => setChanged(await request<Try>(`${at}/${what}`, { method: 'POST', body: {} })), done);
  const retry = async () => {
    const sure = await confirm({ title: 'Send the refund again?', message: `${amountOf(t)} goes back to ${t.name} through the gateway.`, confirmLabel: 'Send it again' });
    if (sure) await step('retry', 'The refund is on its way again.');
  };
  return (
    <DetailPage backTo={base} backLabel="Online payments" hero={(
      <DetailHero title={`${KIND[t.kind]} for ${t.orderNumber}`} subtitle={`${t.name} · ${formatDateTime(t.createdAt)}`} chips={<Chip labels={ONLINE_LABELS} value={t.status} />}
        actions={<>
          {t.canAsk && <ActionButton label="Ask the gateway now" onClick={() => void step('check', 'The gateway was asked. Its answer shows here in a moment.')} />}
          {t.canAsk && <ActionButton label="Reload" onClick={() => { setChanged(null); loaded.reload(); }} />}
          {t.canRetry && manager && <ActionButton label="Send it again" onClick={() => void retry()} />}
        </>}
        stats={<>
          <StatTile label="Amount" value={amountOf(t)} />
          {t.back > 0 && <StatTile label="Given back of it" value={formatMoney(t.back, t.currency)} />}
        </>} />
    )} side={(
      <Facts title="About" columns={1} items={[
        ['Order', <RecordLink key="order" section="orders" id={t.order}>{t.orderNumber}</RecordLink>], ['Return', t.return && <RecordLink key="return" section="returns" id={t.return}>Open the return</RecordLink>],
        ['Email', t.email], ['Gateway', t.provider], ['Payment number', t.payment], ['Refund number', t.refund], ['Paid with', t.method],
        ['The page closes', t.endsAt && formatDateTime(t.endsAt)], ['Last change', formatDateTime(t.updatedAt)],
      ]} />
    )}>
      <What of={t} />
      {t.error && <Card title="What the gateway says"><Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{t.error}</Typography></Card>}
      <Card title="History"><Timeline events={t.events} /></Card>
    </DetailPage>
  );
}

export function OnlinePage({ title }: Readonly<{ title: string }>) {
  const { parts, go } = useSection('online');
  const [id, ...more] = parts;
  if (!id) return <All title={title} onOpen={(to) => go(`/${to}`)} />;
  return more.length ? <Missing onBack={() => go('')} /> : <View key={id} id={id} />;
}
