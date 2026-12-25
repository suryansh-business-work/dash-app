/** What sellers ask the shop for, in a line to work through: new products and changes, places with their postal codes, and removals. */
import { FileChips, fileList, formatMoney, Loading, notifySuccess, Problem, useApi, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { useRef, useState, type ReactNode } from 'react';
import { AddressText, AskDialog, useShop, type Answers, type Ask } from '../common.tsx';
import { AnswerList, plain } from '../programs/Answers.tsx';
import { Heading, label, PLACE_STATUS, REMOVAL_STATUS, REQUEST_STATUS, send, StatusTabs, View, when } from './parts.tsx';
import type { Place, Removal, Request } from './types.ts';

type Act<T> = { label: string; show: (row: T) => boolean; asks: readonly Ask[]; start?: Answers; run: (row: T, values: Answers) => Promise<unknown>; done: string };
type QueueProps<T extends { id: string }> = Readonly<{
  name: string; path: string; statuses: Record<string, string>; columns: Array<DataColumn<T>>; title: (row: T) => string; search: string; empty: string;
  render: (row: T) => ReactNode; acts: ReadonlyArray<Act<T>>;
}>;

/** A list of one kind of request; a click opens the request with what can be done to it. */
function Queue<T extends { id: string }>({ name, path, statuses, columns, title, search, empty, render, acts }: QueueProps<T>) {
  const { manager } = useShop();
  const [open, setOpen] = useState<T | null>(null);
  const [ask, setAsk] = useState<Act<T> | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const close = () => { setAsk(null); setOpen(null); };
  return (
    <>
      <StatusTabs name={`${name} by status`} statuses={statuses}>
        {(status) => <AnswerList<T, { items: T[]; total: number }> key={status} status={status} path={path} label={name} columns={columns} reload={reload} search={search} empty={empty} onOpen={setOpen} rowLabel={title} />}
      </StatusTabs>
      {open && !ask && (
        <View title={title(open)} onClose={close} actions={manager && acts.filter((a) => a.show(open)).map((a) => <Button key={a.label} variant="contained" color="inherit" onClick={() => setAsk(a)}>{a.label}</Button>)}>
          {render(open)}
        </View>
      )}
      {open && ask && (
        <AskDialog title={`${ask.label}: ${title(open)}`} asks={ask.asks} start={ask.start} submitLabel={ask.label} onClose={() => setAsk(null)}
          onSubmit={async (v) => { await ask.run(open, v); notifySuccess(ask.done); reload.current?.(); close(); }} />
      )}
    </>
  );
}

const NOTE: Ask = { key: 'note', label: 'What the seller reads', kind: 'long' };
const MUST: Ask = { ...NOTE, required: true };
const waiting = (row: { status: string }) => row.status === 'pending';
const decision = (path: string, decision: string) => (row: { id: string }, v: Answers) => send(`${path}/${row.id}/review`, { decision, note: v.note });

// ---- Product requests ----

const REQUEST_COLUMNS: Array<DataColumn<Request>> = plain([
  { field: 'title', header: 'Product', hideable: false },
  { field: 'vendorName', header: 'Seller' },
  { field: 'kind', header: 'Asks for', render: (r) => (r.kind === 'new' ? 'A new product' : 'A change') },
  { field: 'status', header: 'Status', render: (r) => label(REQUEST_STATUS, r.status) },
  { field: 'createdAt', header: 'Sent', render: (r) => when(r.createdAt) },
]);

const ASKED: Record<string, string> = { shortDescription: 'Short description', description: 'Description', category: 'Category', brand: 'Brand', returnable: 'Can be returned' };

/** One variant of a request: what it is, its price, how many there are and its parcel. */
function variantLine(v: Record<string, unknown>): string {
  const parcel = [v.weight ? `${String(v.weight)} g` : '', v.length ? `${String(v.length)} × ${String(v.width)} × ${String(v.height)} cm` : ''].filter(Boolean);
  const what = [...((v.options as string[] | undefined) ?? []), String(v.sku || 'No SKU')].join(' / ');
  // A variant that is in the shop keeps its stock whatever the request says.
  return [`${what}: ${formatMoney(Number(v.price ?? 0))}`, ...(v.id ? [] : [`${String(v.stock ?? 0)} in stock`]), ...parcel].join(', ');
}

function RequestBody({ row }: Readonly<{ row: Request }>) {
  const { api, org } = useShop();
  const found = useApi<Request>(`${api}/listings/${row.id}`);
  const r = found.data;
  if (found.error) return <Problem error={found.error} retry={found.reload} />;
  if (!r) return <Loading />;
  const now = r.current?.record.values;
  const { images, name, ...values } = r.input.values;
  const photos = fileList(images);
  const named: Record<string, unknown> = { ...values, ...r.names };
  return (
    <>
      <Typography variant="body2">{r.vendorName} sent {r.kind === 'new' ? 'a new product' : 'a change'} on {when(r.createdAt)}.</Typography>
      {now && <Typography variant="body2">Now in the shop: {String(now.name)}</Typography>}
      <Heading>{String(name)}</Heading>
      {photos.length > 0 && <FileChips files={photos} org={org} />}
      {Object.entries(named).filter(([, value]) => value !== '').map(([key, value]) => <Typography key={key} variant="body2">{ASKED[key] ?? key}: {typeof value === 'boolean' ? (value ? 'Yes' : 'No') : String(value)}</Typography>)}
      <ul>{r.input.variants.map((v, i) => <li key={`${String(v.sku)}-${i}`}>{variantLine(v)}</li>)}</ul>
      {r.note && <Typography variant="body2">Last answer: {r.note}</Typography>}
    </>
  );
}

export function RequestList() {
  const { api } = useShop();
  const acts: ReadonlyArray<Act<Request>> = [
    {
      label: 'Approve', show: waiting, done: 'Approved.',
      asks: [{ key: 'commission', label: 'Commission on this product in percent', help: 'Left empty, the seller\'s.' }, { key: 'publish', label: 'Put a new product on sale at once', kind: 'switch' }, NOTE], start: { publish: true },
      run: (r, v) => send(`${api}/listings/${r.id}/review`, { decision: 'approve', note: v.note, publish: v.publish, ...(v.commission ? { commission: Number(v.commission) } : {}) }),
    },
    { label: 'Ask for changes', show: waiting, done: 'Sent back.', asks: [MUST], run: decision(`${api}/listings`, 'changes') },
    { label: 'Turn down', show: waiting, done: 'Turned down.', asks: [MUST], run: decision(`${api}/listings`, 'reject') },
  ];
  return <Queue<Request> name="Product requests" path="listings" statuses={REQUEST_STATUS} columns={REQUEST_COLUMNS} title={(r) => r.title} search="Search a product" empty="No requests here." render={(r) => <RequestBody row={r} />} acts={acts} />;
}

// ---- Places ----

const PLACE_COLUMNS: Array<DataColumn<Place>> = plain([
  { field: 'name', header: 'Place', hideable: false },
  { field: 'vendorName', header: 'Seller' },
  { field: 'codes', header: 'Postal codes', align: 'right', value: (p) => p.codes || 'All' },
  { field: 'status', header: 'Status', render: (p) => label(PLACE_STATUS, p.status) },
]);

export function PlaceList() {
  const { api } = useShop();
  const run = (decide: string) => decision(`${api}/seller-places`, decide);
  const acts: ReadonlyArray<Act<Place>> = [
    { label: 'Approve', show: waiting, done: 'Approved. The shop has a warehouse for it now.', asks: [NOTE], run: run('approve') },
    { label: 'Ask for changes', show: waiting, done: 'Sent back.', asks: [MUST], run: run('changes') },
    { label: 'Turn down', show: waiting, done: 'Turned down.', asks: [MUST], run: run('reject') },
  ];
  return (
    <Queue<Place> name="Places" path="seller-places" statuses={PLACE_STATUS} columns={PLACE_COLUMNS} title={(p) => `${p.vendorName} - ${p.name}`} search="Search a place" empty="No places here." acts={acts}
      render={(p) => (
        <>
          <AddressText value={p.address} />
          <Typography variant="body2">{p.email}</Typography>
          <Heading>Postal codes</Heading>
          <Typography variant="body2">{p.pincodes.length ? p.pincodes.join(', ') : 'It delivers everywhere.'}</Typography>
          {p.note && <Typography variant="body2">Last answer: {p.note}</Typography>}
        </>
      )} />
  );
}

// ---- Removals ----

const REMOVAL_COLUMNS: Array<DataColumn<Removal>> = plain([
  { field: 'title', header: 'What goes', hideable: false },
  { field: 'vendorName', header: 'Seller' },
  { field: 'status', header: 'Status', render: (r) => label(REMOVAL_STATUS, r.status) },
  { field: 'dueAt', header: 'Goes on', render: (r) => when(r.dueAt) },
  { field: 'blocked', header: 'Open orders', align: 'right', value: (r) => r.blocked || r.openOrders },
]);

export function RemovalList() {
  const { api } = useShop();
  const acts: ReadonlyArray<Act<Removal>> = [
    {
      label: 'Approve', show: (r) => r.status === 'requested', done: 'The notice time started.', start: { days: '' },
      asks: [{ key: 'days', label: 'Days of notice', help: 'Left empty, the usual number.' }, NOTE],
      run: (r, v) => send(`${api}/removals/${r.id}/review`, { decision: 'approve', note: v.note, ...(v.days ? { days: Number(v.days) } : {}) }),
    },
    { label: 'Turn down', show: (r) => r.status === 'requested', done: 'Turned down.', asks: [MUST], run: decision(`${api}/removals`, 'reject') },
    { label: 'Keep it', show: (r) => r.status === 'requested' || r.status === 'notice', done: 'It stays.', asks: [], run: (r) => send(`${api}/removals/${r.id}/cancel`, {}) },
  ];
  return (
    <Queue<Removal> name="Removals" path="removals" statuses={REMOVAL_STATUS} columns={REMOVAL_COLUMNS} title={(r) => `${r.vendorName}: ${r.title}`} search="Search a removal" empty="No removals here." acts={acts}
      render={(r) => (
        <>
          <Typography variant="body2">{r.kind === 'seller' ? 'The whole seller leaves.' : 'One product goes.'} Asked by {r.requestedBy} on {when(r.requestedAt)}.</Typography>
          <Typography variant="body2">Reason: {r.reason}</Typography>
          {r.dueAt && <Typography variant="body2">It goes on {when(r.dueAt)} ({r.noticeDays} days of notice).</Typography>}
          {r.blocked > 0 && <Typography variant="body2" color="warning.main">It waits for {r.blocked} open orders to be sent.</Typography>}
          {r.status === 'requested' && <Typography variant="body2">{r.openOrders} open orders hold products of it.</Typography>}
          {r.note && <Typography variant="body2">Answer: {r.note}</Typography>}
        </>
      )} />
  );
}
