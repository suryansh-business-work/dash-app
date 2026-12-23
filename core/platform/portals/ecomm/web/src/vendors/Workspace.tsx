/** The seller's workspace once the shop approved them: the figures, their orders, products and what they ask for, their places, their own courier and gateway, and leaving. */
import { Card, formatMoney, FormDialog, FormSelect, FormSwitch, FormText, notifySuccess, rules, UrlTabs, useApi, useConfirm, useSchemaForm, y, type DataColumn } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { type Address } from '../api.ts';
import { AddressText, AskDialog, FormAddress, Loaded, Row, useShop, type Ask } from '../common.tsx';
import { amount, count, fitted, fits } from '../checks.ts';
import { AnswerList, plain, Tiles } from '../programs/Answers.tsx';
import { Heading, label, LINK_STATUS, PLACE_STATUS, REMOVAL_STATUS, REQUEST_STATUS, send, StatusTabs, sure, View, when } from './parts.tsx';
import { OrderList } from './Orders.tsx';
import { BankAccount } from './Bank.tsx';
import { PayoutList } from './Payouts.tsx';
import type { Dashboard, Link, Lookups, Place, Removal, Request, Seller, SellerProduct } from './types.ts';

// ---- Overview ----

function Overview() {
  const { api } = useShop();
  const state = useApi<Dashboard>(`${api}/seller/dashboard`);
  return (
    <Loaded state={state}>
      {(d) => (
        <Stack spacing={2}>
          <Tiles items={[
            { label: 'To pack and send', value: d.toShip }, { label: 'Orders this month', value: d.month.orders }, { label: 'Sales this month', value: formatMoney(d.month.sales) },
            { label: 'You get this month', value: formatMoney(d.month.payout), hint: `The shop keeps ${d.commission}%` }, { label: 'Sales so far', value: formatMoney(d.all.sales) }, { label: 'Products', value: d.products },
          ]} />
          <Heading>Best sellers</Heading>
          {d.top.length ? <ul>{d.top.map((t) => <li key={t.product}>{t.name}: {t.units} sold, {formatMoney(t.sales)}</li>)}</ul> : <Typography variant="body2">Nothing sold yet.</Typography>}
          {d.low.length > 0 && <Alert severity="warning">Low on stock: {d.low.map((l) => `${l.name} (${l.stock})`).join(', ')}</Alert>}
        </Stack>
      )}
    </Loaded>
  );
}

// ---- Products ----

const KEEP = ['id', 'sku', 'barcode', 'options', 'price', 'compareAtPrice', 'cost', 'weight', 'length', 'width', 'height', 'image', 'active'];
type Full = { record: { values: Record<string, unknown> }; variants: Array<Record<string, unknown>>; warehouse: string };
const productSchema = y.object({
  name: rules.text().required('Name the product.'), shortDescription: rules.text(), description: rules.text(), category: rules.text(), brand: rules.text(), returnable: y.boolean().defined(),
  sku: rules.text(), price: amount().required('Enter a price such as 120 or 99.50.'), stock: count().required('Enter a whole number.'), warehouse: rules.text(),
});
/** The server names a value of the request by its place in it; the form has them flat. */
const inRequest = (key: string, message: string): [string, string] => [key.replace(/^values\./, '').replace(/^variants\.\d+\./, ''), message];
const idOf = (ref: unknown) => (ref && typeof ref === 'object' ? String((ref as { id: string }).id) : '');

/** Asks the shop for a new product, a change to one, or sends a request again that the shop gave back. `product`: the one to change. `again`: the request to send again. */
function ProductDialog({ product, again, onSent, onClose }: Readonly<{ product?: string; again?: Request; onSent: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const lookups = useApi<Lookups>(`${api}/seller/lookups`);
  const current = useApi<Full>(product ? `${api}/seller/products/${product}` : null);
  if (!lookups.data || (product && !current.data)) return null;
  return <ProductForm lookups={lookups.data} current={current.data} again={again} product={product} onSent={onSent} onClose={onClose} />;
}

function ProductForm({ lookups, current, again, product, onSent, onClose }: Readonly<{ lookups: Lookups; current: Full | null; again?: Request; product?: string; onSent: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const values = again?.input.values ?? current?.record.values ?? {};
  const first = again?.input.variants[0] ?? current?.variants[0];
  const single = !current || current.variants.length <= 1;
  const form = useSchemaForm(productSchema, {
    defaultValues: {
      name: String(values.name ?? ''), shortDescription: String(values.shortDescription ?? ''), description: String(values.description ?? ''), category: typeof values.category === 'string' ? values.category : idOf(values.category),
      brand: typeof values.brand === 'string' ? values.brand : idOf(values.brand), returnable: values.returnable !== false, sku: String(first?.sku ?? ''), price: String(first?.price ?? ''), stock: String(first?.stock ?? 0),
      warehouse: String((again ? '' : current?.warehouse) ?? ''),
    },
    onSubmit: async ({ sku, price, stock, warehouse, category, brand, ...rest }) => {
      const named = { ...rest, ...(category ? { category } : {}), ...(brand ? { brand } : {}) };
      const kept = (current?.variants ?? []).map((v) => Object.fromEntries(KEEP.filter((k) => v[k] !== null && v[k] !== undefined).map((k) => [k, v[k]])));
      const variants = current ? (single ? [{ ...kept[0], sku, price }] : kept) : [{ sku, price, stock: Number(stock) }];
      const input = { values: named, variants, ...(warehouse ? { warehouse } : {}) };
      await fitted(send(again ? `${api}/seller/listings/${again.id}` : `${api}/seller/listings`, again ? { input } : { product, input }, again ? 'PUT' : 'POST'), inRequest);
      notifySuccess('Sent. The shop will look at it.');
      onSent();
      onClose();
    },
  });
  const named = (items: Array<{ id: string; name: string }>) => items.map((i) => ({ value: i.id, label: i.name }));
  return (
    <FormDialog title={product ? 'Ask for a change' : 'Ask for a new product'} submitLabel="Send to the shop" form={form} onClose={onClose}
      description="Nothing changes in the shop until the shop approves it.">
      <FormText name="name" label="Name" size="small" required />
      <FormText name="shortDescription" label="Short description" size="small" />
      <FormText name="description" label="Description" size="small" multiline minRows={3} />
      <Row>
        <FormSelect name="category" label="Category" size="small" options={named(lookups.categories)} none="None" />
        <FormSelect name="brand" label="Brand" size="small" options={named(lookups.brands)} none="None" />
      </Row>
      {single && (
        <Row columns={3}>
          <FormText name="sku" label="SKU" size="small" hint="Left empty, one is made." />
          <FormText name="price" label="Price" size="small" required />
          {!current && <FormText name="stock" label="Stock to start with" size="small" required />}
        </Row>
      )}
      {lookups.places.length > 0 && <FormSelect name="warehouse" label="Ships from" size="small" options={named(lookups.places)} none="Your only place" />}
      <FormSwitch name="returnable" label="Can be returned" />
    </FormDialog>
  );
}

const PRODUCT_COLUMNS: Array<DataColumn<SellerProduct>> = plain([
  { field: 'name', header: 'Product', hideable: false },
  { field: 'status', header: 'In the shop', render: (p) => label({ active: 'On sale', draft: 'Draft', archived: 'Archived' }, p.status) },
  { field: 'sku', header: 'SKU' },
  { field: 'price', header: 'Price', align: 'right', render: (p) => formatMoney(Number(p.price ?? 0)) },
  { field: 'stock', header: 'Stock', align: 'right' },
  { field: 'waiting', header: 'A change waits', render: (p) => (p.waiting ? 'Yes' : '') },
]);
const REQUEST_COLUMNS: Array<DataColumn<Request>> = plain([
  { field: 'title', header: 'Product', hideable: false },
  { field: 'kind', header: 'Asks for', render: (r) => (r.kind === 'new' ? 'A new product' : 'A change') },
  { field: 'status', header: 'Status', render: (r) => label(REQUEST_STATUS, r.status) },
  { field: 'createdAt', header: 'Sent', render: (r) => when(r.createdAt) },
]);

function Products() {
  const { api } = useShop();
  const confirm = useConfirm();
  const [open, setOpen] = useState<{ product?: string; again?: Request } | null>(null);
  const [seen, setSeen] = useState<Request | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const again = useRef<(() => void) | null>(null);
  const sent = () => { reload.current?.(); again.current?.(); };
  return (
    <Stack spacing={2}>
      <Button variant="contained" color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => setOpen({})}>Ask for a new product</Button>
      <Heading>Your products</Heading>
      <AnswerList<SellerProduct, { items: SellerProduct[]; total: number }> status="" path="seller/products" label="Your products" columns={PRODUCT_COLUMNS} reload={reload} search="Search a product" empty="No products yet." onOpen={(p) => setOpen({ product: p.id })} rowLabel={(p) => p.name} />
      <Heading>What you asked for</Heading>
      <StatusTabs name="Requests by status" statuses={REQUEST_STATUS}>
        {(status) => <AnswerList<Request, { items: Request[]; total: number }> key={status} status={status} path="seller/listings" label="Your requests" columns={REQUEST_COLUMNS} reload={again} search="Search a request" empty="No requests here." onOpen={setSeen} rowLabel={(r) => r.title} />}
      </StatusTabs>
      {open && <ProductDialog {...open} onSent={sent} onClose={() => setOpen(null)} />}
      {seen && (
        <View title={seen.title} onClose={() => setSeen(null)} actions={<>
          {seen.status === 'changes' && <Button variant="contained" color="inherit" onClick={() => { setOpen({ again: seen, product: seen.product || undefined }); setSeen(null); }}>Change and send again</Button>}
          {['pending', 'changes'].includes(seen.status) && <Button color="inherit" onClick={async () => {
            if (await sure(confirm, { title: 'Take the request back?', confirmLabel: 'Take it back' }, () => send(`${api}/seller/listings/${seen.id}/withdraw`, {}), 'The request was taken back.')) { sent(); setSeen(null); }
          }}>Take it back</Button>}
        </>}>
          {label(REQUEST_STATUS, seen.status)}
          <Typography variant="body2">{seen.kind === 'new' ? 'A new product' : 'A change to a product'}, sent {when(seen.createdAt)}.</Typography>
          {seen.note && <Alert severity="info">The shop says: {seen.note}</Alert>}
        </View>
      )}
    </Stack>
  );
}

// ---- Places ----

const placeSchema = y.object({
  name: rules.text().required('Name the place.'), email: rules.text(), pincodes: rules.text(20_000),
  address: y.object({
    name: rules.text().required('Say who hands the parcels over.'), phone: rules.text().required('Enter a phone number.'), line1: rules.text().required('Fill this in.'), line2: rules.text(),
    city: rules.text().required('Fill this in.'), region: rules.text(), postalCode: rules.text().required('Fill this in.'), country: rules.text().required('Fill this in.'),
  }),
});
const inPlace = (key: string, message: string): [string, string] => [key.replace(/^pincodes\..*$/, 'pincodes'), message];
const NO_ADDRESS: Address = { name: '', phone: '', line1: '', line2: '', city: '', region: '', postalCode: '', country: '' };

function PlaceDialog({ place, onSaved, onClose }: Readonly<{ place?: Place; onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const form = useSchemaForm(placeSchema, {
    defaultValues: { name: place?.name ?? '', email: place?.email ?? '', pincodes: place?.pincodes.join('\n') ?? '', address: place?.address ?? NO_ADDRESS },
    onSubmit: async ({ pincodes, ...rest }) => {
      const body = { ...rest, pincodes: pincodes.split(/[\s,;]+/).filter(Boolean) };
      await fitted(send(place ? `${api}/seller/places/${place.id}` : `${api}/seller/places`, body, place ? 'PUT' : 'POST'), inPlace);
      notifySuccess('Sent. The shop will look at it.');
      onSaved();
      onClose();
    },
  });
  return (
    <FormDialog title={place ? `Change ${place.name}` : 'Add a place'} submitLabel="Send to the shop" form={form} onClose={onClose}
      description="Where you keep what you sell and send it from. The shop approves a place before anything is delivered from it.">
      <FormText name="name" label="Name of the place" size="small" required />
      <FormText name="email" label="Email for pick-up notices" size="small" />
      <FormAddress name="address" group="Who hands the parcels over, and where" />
      <FormText name="pincodes" label="Postal codes you deliver to" size="small" multiline minRows={3} hint="One per line. Left empty, you deliver everywhere." />
    </FormDialog>
  );
}

function Places() {
  const { api } = useShop();
  const confirm = useConfirm();
  const state = useApi<{ items: Place[] }>(`${api}/seller/places`);
  const [open, setOpen] = useState<Place | 'new' | null>(null);
  return (
    <Stack spacing={1.5}>
      <Button variant="contained" color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => setOpen('new')}>Add a place</Button>
      <Loaded state={state}>
        {({ items }) => (items.length ? items.map((p) => (
          <Card key={p.id} title={p.name} action={<>
            <Button color="inherit" onClick={() => setOpen(p)}>Change</Button>
            <Button color="inherit" onClick={async () => {
              if (await sure(confirm, { title: `Delete ${p.name}?`, confirmLabel: 'Delete', destructive: true }, () => send(`${api}/seller/places/${p.id}`, undefined, 'DELETE'), 'The place was deleted.')) state.reload();
            }}>Delete</Button>
          </>}>
            {label(PLACE_STATUS, p.status)}
            <AddressText value={p.address} />
            <Typography variant="body2">{p.pincodes.length ? `Delivers to ${p.pincodes.join(', ')}` : 'Delivers everywhere.'}</Typography>
            {p.note && <Alert severity="info">The shop says: {p.note}</Alert>}
          </Card>
        )) : <Typography color="text.secondary">No places yet. Add the place you send parcels from.</Typography>)}
      </Loaded>
      {open && <PlaceDialog place={open === 'new' ? undefined : open} onSaved={state.reload} onClose={() => setOpen(null)} />}
    </Stack>
  );
}

// ---- Own courier and gateway ----

const connectSchema = y.object({
  mode: rules.text().required('Choose one.'), name: rules.text(), trackingUrl: fits((t) => /^https?:\/\/\S+$/.test(t), 'Start with https:// and use {awb} where the parcel number goes.'), note: rules.text(),
});

function ConnectDialog({ which, link, onSaved, onClose }: Readonly<{ which: 'courier' | 'gateway'; link: Link; onSaved: () => void; onClose: () => void }>) {
  const { api } = useShop();
  const form = useSchemaForm(connectSchema, {
    defaultValues: { mode: link.mode, name: link.name, trackingUrl: link.trackingUrl, note: link.note },
    onSubmit: async (values) => {
      await send(`${api}/seller/connect/${which}`, values, 'PUT');
      notifySuccess('Sent. The shop will look at it.');
      onSaved();
      onClose();
    },
  });
  const own = form.watch('mode') === 'own';
  return (
    <FormDialog title={which === 'courier' ? 'Your courier' : 'Your payment gateway'} submitLabel="Send to the shop" form={form} onClose={onClose}
      description="Only what the shop needs to know. Keys and passwords never go here: the shop keeps them in Integrations.">
      <FormSelect name="mode" label="Who does it" size="small" options={[{ value: 'shop', label: 'The shop\'s own' }, { value: 'own', label: 'My own' }]} />
      {own && <FormText name="name" label={which === 'courier' ? 'Name of the courier' : 'Name of the gateway'} size="small" />}
      {own && which === 'courier' && <FormText name="trackingUrl" label="Tracking page" size="small" hint="With {awb} where the parcel number goes, such as https://track.example.com/{awb}" />}
      {own && <FormText name="note" label="What the shop should know" size="small" multiline minRows={2} hint="The name of the connection in Integrations, not a key." />}
    </FormDialog>
  );
}

function Connect() {
  const { api } = useShop();
  const state = useApi<Seller>(`${api}/seller`);
  const [open, setOpen] = useState<'courier' | 'gateway' | null>(null);
  return (
    <Loaded state={state}>
      {(s) => (
        <Stack spacing={1.5}>
          {(['courier', 'gateway'] as const).map((which) => {
            const link = s.connect[which];
            return (
              <Card key={which} title={which === 'courier' ? 'Courier' : 'Payment gateway'} action={<Button color="inherit" onClick={() => setOpen(which)}>Change</Button>}>
                {label(LINK_STATUS, link.status)}
                <Typography variant="body2">{link.mode === 'own' ? `${link.name} ${link.note}` : 'The shop\'s own is used.'}</Typography>
                {link.answer && <Alert severity="info">The shop says: {link.answer}</Alert>}
              </Card>
            );
          })}
          {open && <ConnectDialog which={open} link={s.connect[open]} onSaved={state.reload} onClose={() => setOpen(null)} />}
        </Stack>
      )}
    </Loaded>
  );
}

// ---- Leaving ----

const LEAVE: readonly Ask[] = [{ key: 'why', label: 'Why', kind: 'long', required: true }];

function Removals() {
  const { api } = useShop();
  const confirm = useConfirm();
  const state = useApi<{ items: Removal[] }>(`${api}/seller/removals`);
  const products = useApi<{ items: SellerProduct[] }>(`${api}/seller/products?pageSize=100`);
  const [ask, setAsk] = useState<string | null>(null);
  const asks: readonly Ask[] = [{ key: 'product', label: 'Product to take away', kind: 'choice', required: true, options: (products.data?.items ?? []).map((p) => ({ value: p.id, label: p.name })) }, ...LEAVE];
  return (
    <Stack spacing={1.5}>
      <Typography variant="body2" color="text.secondary">The shop answers and gives notice before anything goes. Orders that are open are sent first.</Typography>
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
        <Button color="inherit" variant="outlined" onClick={() => setAsk('product')}>Take a product away</Button>
        <Button color="inherit" variant="outlined" onClick={() => setAsk('seller')}>Leave the shop</Button>
      </Stack>
      <Loaded state={state}>
        {({ items }) => (items.length ? items.map((r) => (
          <Card key={r.id} title={r.title} action={['requested', 'notice'].includes(r.status) && (
            <Button color="inherit" onClick={async () => {
              if (await sure(confirm, { title: 'Keep it?', message: 'The request is taken back.', confirmLabel: 'Keep it' }, () => send(`${api}/seller/removals/${r.id}/cancel`, {}), 'The request was taken back.')) state.reload();
            }}>Take it back</Button>
          )}>
            {label(REMOVAL_STATUS, r.status)}
            <Typography variant="body2">{r.reason}</Typography>
            {r.dueAt && <Typography variant="body2">It goes on {when(r.dueAt)}.</Typography>}
            {r.note && <Alert severity="info">The shop says: {r.note}</Alert>}
          </Card>
        )) : <Typography color="text.secondary">Nothing asked for.</Typography>)}
      </Loaded>
      {ask && (
        <AskDialog title={ask === 'seller' ? 'Leave the shop' : 'Take a product away'} asks={ask === 'seller' ? LEAVE : asks} submitLabel="Send to the shop" onClose={() => setAsk(null)}
          onSubmit={async (v) => { await send(`${api}/seller/removals`, { ...(ask === 'seller' ? {} : { product: v.product }), reason: v.why }); notifySuccess('Sent. The shop will answer.'); state.reload(); }} />
      )}
    </Stack>
  );
}

const TABS = [
  { value: 'overview', label: 'Overview' }, { value: 'orders', label: 'Orders' }, { value: 'products', label: 'Products' }, { value: 'places', label: 'Places' },
  { value: 'payouts', label: 'Payouts' }, { value: 'connect', label: 'Courier and gateway' }, { value: 'leave', label: 'Leaving' },
];

export function Workspace() {
  return (
    <UrlTabs label="Seller pages" items={TABS}>
      {(tab) => {
        if (tab === 'orders') return <OrderList base="seller/orders" seller />;
        if (tab === 'products') return <Products />;
        if (tab === 'places') return <Places />;
        if (tab === 'payouts') return <Stack spacing={2}><Heading>Bank account for payouts</Heading><BankAccount path="seller/bank" can /><Heading>Payouts</Heading><PayoutList staff={false} /></Stack>;
        if (tab === 'connect') return <Connect />;
        if (tab === 'leave') return <Removals />;
        return <Overview />;
      }}
    </UrlTabs>
  );
}
