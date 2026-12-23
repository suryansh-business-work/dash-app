/** The Sellers section: who sells in the shop, their applications, the products, places and removals they ask for, the commission offers and the terms they agree to. */
import { formatMoney, Loading, notifySuccess, Problem, SectionHeader, UrlTabs, useApi, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import Stack from '@mui/material/Stack';
import { useRef, useState } from 'react';
import { AddressText, AskDialog, useShop, type Ask } from '../common.tsx';
import { AnswerList, plain } from '../programs/Answers.tsx';
import { OfferList, Terms } from './Offers.tsx';
import { OrderList } from './Orders.tsx';
import { BankAccount } from './Bank.tsx';
import { PayDialog, PayoutList } from './Payouts.tsx';
import { PlaceList, RemovalList, RequestList } from './Queues.tsx';
import { Heading, History, LINK_STATUS, label, SELLER_STATUS, send, StatusTabs, View, when } from './parts.tsx';
import type { Link, Seller } from './types.ts';

const percent = (n: number) => `${n}%`;
const NOTE: Ask = { key: 'note', label: 'What the seller reads', kind: 'long' };
const MUST: Ask = { ...NOTE, required: true };
const COMMISSION: Ask = { key: 'commission', label: 'Commission in percent', help: 'Up to two decimals. Left empty, the usual one.' };

type Action = { label: string; decision: string; asks: readonly Ask[]; when: string };
const ACTIONS: readonly Action[] = [
  { label: 'Approve', decision: 'approve', asks: [COMMISSION, NOTE], when: 'pending' },
  { label: 'Ask for changes', decision: 'changes', asks: [MUST], when: 'pending' },
  { label: 'Turn down', decision: 'reject', asks: [MUST], when: 'pending' },
  { label: 'Pause', decision: 'suspend', asks: [MUST], when: 'approved' },
  { label: 'Let them sell again', decision: 'reinstate', asks: [NOTE], when: 'suspended' },
];
const EDIT: readonly Ask[] = [
  { key: 'name', label: 'Name', required: true },
  { key: 'commission', label: 'Commission in percent', required: true },
  { key: 'visible', label: 'Show the seller and their products on the shop page', kind: 'switch' },
  { key: 'logo', label: 'Address of the logo (https)', help: 'Shown on the seller\'s page of the shop.' },
  { key: 'about', label: 'What the seller\'s page says', kind: 'long' },
  { key: 'staffNote', label: 'Your own note, the seller never sees it', kind: 'long' },
];
const LOGIN: readonly Ask[] = [{ key: 'email', label: 'Email of a member of the organization', required: true }, { key: 'add', label: 'Let them open the seller pages', kind: 'switch' }];

/** A courier or a gateway the seller wants to use as their own. */
function Connection({ which, link, onAnswer }: Readonly<{ which: string; link: Link; onAnswer: (which: string) => void }>) {
  const waiting = link.status === 'review';
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
      <Typography sx={{ minWidth: 80 }}>{which === 'courier' ? 'Courier' : 'Gateway'}</Typography>
      {label(LINK_STATUS, link.status)}
      <Typography variant="body2">{link.mode === 'own' ? `${link.name} ${link.note}` : 'The shop\'s own'}</Typography>
      {(waiting || link.status === 'approved') && <Button color="inherit" onClick={() => onAnswer(which)}>Answer</Button>}
    </Stack>
  );
}

const LINK_ANSWER: readonly Ask[] = [
  { key: 'decision', label: 'Your answer', kind: 'choice', required: true, options: [{ value: 'approve', label: 'Approve' }, { value: 'reject', label: 'Turn down' }, { value: 'disconnect', label: 'Disconnect' }] },
  NOTE,
];

/** One seller with everything staff decide about them. */
function SellerView({ id, onChanged, onClose }: Readonly<{ id: string; onChanged: () => void; onClose: () => void }>) {
  const { api, manager } = useShop();
  const found = useApi<Seller>(`${api}/vendors/${id}`);
  const [ask, setAsk] = useState<{ title: string; asks: readonly Ask[]; start?: Record<string, string | boolean>; run: (v: Record<string, string | boolean>) => Promise<unknown>; label?: string } | null>(null);
  const [orders, setOrders] = useState(false);
  const [pay, setPay] = useState(false);
  const s = found.data;
  if (found.error) return <Problem error={found.error} retry={found.reload} />;
  if (!s) return <Loading />;
  const done = (text: string) => { notifySuccess(text); found.reload(); onChanged(); };
  const decide = (a: Action) => setAsk({
    title: `${a.label}: ${s.name}`, asks: a.asks, label: a.label,
    run: async (v) => { await send(`${api}/vendors/${id}/review`, { decision: a.decision, note: v.note, ...(v.commission ? { commission: Number(v.commission) } : {}) }); done('Saved.'); },
  });
  if (ask) return <AskDialog title={ask.title} asks={ask.asks} start={ask.start} submitLabel={ask.label ?? 'Save'} onSubmit={ask.run} onClose={() => setAsk(null)} />;
  if (pay) return <PayDialog seller={id} name={s.name} onDone={() => { found.reload(); onChanged(); }} onClose={() => setPay(false)} />;
  if (orders) return <View title={`Orders of ${s.name}`} onClose={() => setOrders(false)}><OrderList base={`vendors/${id}/orders`} seller={false} /></View>;
  const acts = manager ? ACTIONS.filter((a) => a.when === s.status) : [];
  const answer = (which: string) => setAsk({
    title: `${which === 'courier' ? 'Courier' : 'Gateway'} of ${s.name}`, asks: LINK_ANSWER,
    run: async (v) => { await send(`${api}/vendors/${id}/connect/${which}`, v, 'PUT'); done('Saved.'); },
  });
  return (
    <View title={s.name} onClose={onClose} actions={<>
      <Button color="inherit" onClick={() => setOrders(true)}>Orders</Button>
      {manager && <Button color="inherit" onClick={() => setPay(true)}>Pay out</Button>}
      {manager && <Button color="inherit" onClick={() => setAsk({
        title: `Logins of ${s.name}`, asks: LOGIN, start: { add: true }, label: 'Save',
        run: async (v) => { await send(`${api}/vendors/${id}/logins`, v); done('Saved.'); },
      })}>Logins</Button>}
      {manager && <Button color="inherit" onClick={() => setAsk({
        title: `Change ${s.name}`, asks: EDIT, label: 'Save', start: { name: s.name, commission: String(s.commission), visible: s.visible, logo: s.profile.logo ?? '', about: s.profile.about, staffNote: s.staffNote as string },
        run: async (v) => { await send(`${api}/vendors/${id}`, { name: v.name, commission: Number(v.commission), visible: v.visible, logo: v.logo, about: v.about, staffNote: v.staffNote }, 'PUT'); done('Saved.'); },
      })}>Change</Button>}
      {acts.map((a) => <Button key={a.decision} variant="contained" color="inherit" onClick={() => decide(a)}>{a.label}</Button>)}
    </>}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        {label(SELLER_STATUS, s.status)}
        <Typography variant="body2">Commission {percent(s.commission)} · {s.products ?? 0} products · {s.figures?.orders ?? 0} orders · sales {formatMoney(s.figures?.sales ?? 0)}</Typography>
      </Stack>
      <Typography variant="body2">Logins: {s.users.join(', ') || 'none'}. {s.visible ? 'Shown on the shop page.' : 'Hidden from the shop page.'}</Typography>
      <Heading>Business</Heading>
      <Typography variant="body2">{[s.profile.legalName, s.profile.taxId, s.profile.website].filter(Boolean).join(' · ') || 'Nothing written yet.'}</Typography>
      {s.profile.about && <Typography variant="body2">{s.profile.about}</Typography>}
      <AddressText value={s.address} />
      <Heading>Papers</Heading>
      {s.papers.length ? <ul>{s.papers.map((p) => <li key={`${p.kind}-${p.number}`}>{p.kind}: {p.number} {p.note}</li>)}</ul> : <Typography variant="body2">No papers sent.</Typography>}
      <Typography variant="body2">{s.consent ? `Agreed to version ${s.consent.version} of the terms on ${when(s.consent.at)} (${s.consent.by}).` : 'Has not agreed to the terms yet.'}</Typography>
      {s.note && <Typography variant="body2">Last answer to the seller: {s.note}</Typography>}
      {s.staffNote && <Typography variant="body2">Your note: {s.staffNote}</Typography>}
      <Heading>Own courier and gateway</Heading>
      <Connection which="courier" link={s.connect.courier} onAnswer={answer} />
      <Connection which="gateway" link={s.connect.gateway} onAnswer={answer} />
      <Heading>Bank account for payouts</Heading>
      <BankAccount path={`vendors/${id}/bank`} can={manager} />
      <Heading>What happened</Heading>
      <History seller={s} />
    </View>
  );
}

const COLUMNS: Array<DataColumn<Seller>> = plain([
  { field: 'name', header: 'Seller', hideable: false },
  { field: 'status', header: 'Status', render: (s) => label(SELLER_STATUS, s.status) },
  { field: 'commission', header: 'Commission', align: 'right', render: (s) => percent(s.commission) },
  { field: 'products', header: 'Products', align: 'right' },
  { field: 'orders', header: 'Orders', align: 'right', value: (s) => s.figures?.orders ?? 0 },
  { field: 'sales', header: 'Sales', align: 'right', render: (s) => formatMoney(s.figures?.sales ?? 0) },
  { field: 'submittedAt', header: 'Sent', render: (s) => when(s.submittedAt) },
]);

const NEW: readonly Ask[] = [
  { key: 'name', label: 'Name of the seller', required: true },
  { key: 'email', label: 'Email of a member of the organization', required: true, help: 'They open the seller pages with their own login.' },
  COMMISSION,
];

function SellerList() {
  const { api, manager } = useShop();
  const [open, setOpen] = useState<string | 'new' | null>(null);
  const reload = useRef<(() => void) | null>(null);
  return (
    <Stack spacing={1.5}>
      {manager && <Button variant="contained" color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => setOpen('new')}>Add a seller</Button>}
      <StatusTabs name="Sellers by status" statuses={SELLER_STATUS}>
        {(status) => <AnswerList<Seller, { items: Seller[]; total: number }> key={status} status={status} path="vendors" label="Sellers" columns={COLUMNS} reload={reload} search="Search name or email" empty="No sellers here."
          onOpen={(s) => setOpen(s.id)} rowLabel={(s) => s.name} />}
      </StatusTabs>
      {open === 'new' && (
        <AskDialog title="Add a seller" asks={NEW} submitLabel="Add" onClose={() => setOpen(null)}
          onSubmit={async (v) => { await send(`${api}/vendors`, { name: v.name, email: v.email, ...(v.commission ? { commission: Number(v.commission) } : {}) }); notifySuccess('The seller was added.'); reload.current?.(); }} />
      )}
      {open && open !== 'new' && <SellerView id={open} onChanged={() => reload.current?.()} onClose={() => setOpen(null)} />}
    </Stack>
  );
}

const StaffPayouts = () => <PayoutList staff />;

const TABS = [
  { value: 'sellers', label: 'Sellers' }, { value: 'requests', label: 'Product requests' }, { value: 'places', label: 'Places' },
  { value: 'removals', label: 'Removals' }, { value: 'payouts', label: 'Payouts' }, { value: 'offers', label: 'Commission offers' }, { value: 'terms', label: 'Terms' },
];
const PANELS: Record<string, () => React.JSX.Element> = { sellers: SellerList, requests: RequestList, places: PlaceList, removals: RemovalList, payouts: StaffPayouts, offers: OfferList, terms: Terms };

export function SellersPage({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="Businesses that sell their own products in the shop. They apply, you approve them and what they list, and the shop keeps its commission." />
      <UrlTabs label="Sellers" items={TABS}>{(tab) => { const Panel = PANELS[tab]!; return <Panel />; }}</UrlTabs>
    </Stack>
  );
}
