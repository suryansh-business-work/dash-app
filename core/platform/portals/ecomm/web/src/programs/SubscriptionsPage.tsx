/** The Subscriptions section: what shoppers get again every few weeks at `/o/:org/subscriptions`, one of them at `…/:id`. */
import { ActionButton, Card, DetailHero, DetailPage, formatDate, formatDateTime, notifySuccess, request, SectionHeader, StatTile, useApi, useConfirm } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { useRef, useState } from 'react';
import type { Settings } from '../api.ts';
import { act, AddressText, Facts, Missing, RecordLink, Timeline, useSection, useShop } from '../common.tsx';
import { SUBSCRIPTION_LABELS } from '../labels.ts';
import { everyWeeks, SubscriptionDialog, type How, type Subscription } from '../subscriptions.tsx';
import { Answers, Chip, Off, plain, Tiles } from './Answers.tsx';

/** `failures`: orders that could not be placed, one after the other. */
export type Subscribed = Subscription & { customer: string; email: string; failures: number };
/** `soon`: due within a week. */
export type Subscriptions = { items: Subscribed[]; total: number; active: number; paused: number; failing: number; soon: number; on: boolean };

const WAYS: Record<How, string> = { delivery: 'Ordered by the shop', online: 'Ordered by the shop, paid online', remind: 'Reminded by email' };
const stateOf = (s: Subscribed) => (s.failures > 0 && s.status === 'active' ? 'failing' : s.status);

const COLUMNS = plain<Subscribed>([
  { field: 'title', header: 'Product', hideable: false, minWidth: 200, value: (s) => `${s.quantity} x ${s.title}` },
  { field: 'name', header: 'Shopper', render: (s) => <RecordLink section="customers" id={s.customer}>{s.name}</RecordLink> },
  { field: 'weeks', header: 'How often', value: (s) => everyWeeks(s.weeks) },
  { field: 'how', header: 'How', value: (s) => WAYS[s.how] },
  { field: 'nextAt', header: 'Next', render: (s) => (s.nextAt && s.status === 'active' ? formatDate(s.nextAt) : '') },
  { field: 'runs', header: 'Orders', align: 'right' },
  { field: 'status', header: 'Status', render: (s) => <Chip labels={SUBSCRIPTION_LABELS} value={stateOf(s)} /> },
]);

function All({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const [answer, setAnswer] = useState<Subscriptions | null>(null);
  const reload = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="What shoppers get again every few weeks for less. The shop orders it for them, or writes when it is time." />
      {answer && !answer.on && <Off>Shoppers cannot subscribe now, and nothing is ordered for those who did.</Off>}
      {answer && (
        <Tiles items={[
          { label: 'Active', value: answer.active }, { label: 'Due within a week', value: answer.soon }, { label: 'Paused', value: answer.paused },
          { label: 'Could not be ordered', value: answer.failing, hint: 'Tried again the next day, paused after three times' },
        ]} />
      )}
      <Answers<Subscribed, Subscriptions> path="subscriptions" label="Subscriptions" columns={COLUMNS} tabs={SUBSCRIPTION_LABELS} onAnswer={setAnswer} reload={reload} onOpen={(s) => onOpen(s.id)} rowLabel={(s) => s.title}
        search="Search name, email, product or order" empty="No subscriptions here." />
    </Stack>
  );
}

function View({ id }: Readonly<{ id: string }>) {
  const { api } = useShop();
  const { base } = useSection('subscriptions');
  const at = `${api}/subscriptions/${encodeURIComponent(id)}`;
  const loaded = useApi<Subscribed>(at);
  const settings = useApi<Settings>(`${api}/settings`).data;
  const confirm = useConfirm();
  const [changed, setChanged] = useState<Subscribed | null>(null);
  const [editing, setEditing] = useState(false);
  const s = changed ?? loaded.data;
  if (!s) return <DetailPage backTo={base} backLabel="Subscriptions" hero={null} loading={!loaded.error} error={loaded.error} onRetry={loaded.reload} />;
  const send = async (body: Record<string, unknown>) => setChanged(await request<Subscribed>(at, { method: 'POST', body }));
  const step = (what: string, done: string) => void act(() => send({ what }), done);
  const cancel = async () => {
    const sure = await confirm({ title: 'Cancel this subscription?', message: `${s.name} gets an email about it. A cancelled one cannot go on.`, confirmLabel: 'Cancel the subscription', destructive: true });
    if (sure) step('cancel', 'The subscription was cancelled.');
  };
  const active = s.status === 'active';
  const live = active || s.status === 'paused';
  return (
    <DetailPage backTo={base} backLabel="Subscriptions" hero={(
      <DetailHero title={`${s.quantity} x ${s.title}`} subtitle={`${s.name} · since ${formatDate(s.createdAt)}`} chips={<Chip labels={SUBSCRIPTION_LABELS} value={stateOf(s)} />}
        actions={live && <>
          {active && <ActionButton label="Skip the next one" onClick={() => step('skip', 'The next one was skipped.')} />}
          {active ? <ActionButton label="Pause" onClick={() => step('pause', 'The subscription is paused.')} /> : <ActionButton label="Let it go on" onClick={() => step('resume', 'The subscription goes on.')} />}
          {settings && <ActionButton label="Change" onClick={() => setEditing(true)} />}
          <ActionButton label="Cancel" onClick={() => void cancel()} />
        </>}
        stats={<>
          <StatTile label="Next" value={active ? formatDate(s.nextAt!) : 'None'} />
          <StatTile label="How often" value={everyWeeks(s.weeks)} />
          <StatTile label="Costs less" value={`${s.percent}%`} />
          <StatTile label="Orders" value={s.runs} />
        </>} />
    )} side={(
      <Facts title="About" columns={1} items={[
        ['Shopper', <RecordLink key="who" section="customers" id={s.customer}>{s.name}</RecordLink>], ['Email', s.email], ['Phone', s.phone],
        ['Product', <RecordLink key="what" section="products" id={s.product}>{s.title}</RecordLink>], ['How', WAYS[s.how]],
        ['Newest order', s.order && `${s.order}, ${formatDateTime(s.lastAt!)}`], ['Failed in a row', s.failures || null], ['Sent to', <AddressText key="to" value={s.delivery} />],
      ]} />
    )}>
      <Card title="History"><Timeline events={s.events} /></Card>
      {editing && (
        <SubscriptionDialog title="Change the subscription" description={`${s.name} gets an email about it.`} submitLabel="Save" start={s} onClose={() => setEditing(false)}
          choices={{ weeks: settings!.subscriptionWeeks, least: 1, most: settings!.maxPerLine, delivery: settings!.codOn, online: settings!.onlineOn }}
          onSubmit={async ({ name: _, ...change }) => { await send(change); notifySuccess('The subscription was changed.'); }} />
      )}
    </DetailPage>
  );
}

export function SubscriptionsPage({ title }: Readonly<{ title: string }>) {
  const { parts, go } = useSection('subscriptions');
  const [id, ...more] = parts;
  if (!id) return <All title={title} onOpen={(to) => go(`/${to}`)} />;
  return more.length ? <Missing onBack={() => go('')} /> : <View key={id} id={id} />;
}
