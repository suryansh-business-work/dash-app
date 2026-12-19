/** The page of one product: how it sells, its variants and their stock, what it still needs, and its latest stock movements. */
import { ActionButton, Card, DetailHero, DetailPage, Empty, fileUrl, formatDate, formatDateTime, formatMoney, ModuleDataTable, plainTextOf, request, ScrollBox, SpecChart, StatTile, useApi, useChoices, useConfirm, usePortal, type ColumnFilter } from '@dashapp/platform-ui';
import CheckCircle from '@mui/icons-material/CheckCircleOutlined';
import ErrorOutline from '@mui/icons-material/ErrorOutlineOutlined';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { AdjustStock } from '../AdjustStock.tsx';
import { num, photosOf, text, yes, type Activity as Days, type Pair, type Product, type Variant } from '../api.ts';
import { act, ChoiceChip, Facts, Loaded, Photo, useSection, useShop } from '../common.tsx';
import { ProductLabels } from '../print/ProductLabels.tsx';

/** The parcel of a variant: `200 g · 30 × 20 × 5 cm`, as far as it is known. */
function parcelOf({ weight, length, width, height }: Variant): string {
  const sides = [length, width, height];
  return [weight !== null && `${weight} g`, sides.some((n) => n !== null) && `${sides.map((n) => n ?? '?').join(' × ')} cm`].filter(Boolean).join(' · ');
}

/** What is on the shelf now: `Batch B7 · keeps until 1 Mar 2027`, and how many one order may hold. */
function shelfOf({ batch, madeOn, expiresOn, expired, least, most }: Variant): string {
  return [
    batch && `Batch ${batch}`, madeOn && `made ${formatDate(madeOn)}`, expiresOn && `${expired ? 'past its date since' : 'keeps until'} ${formatDate(expiresOn)}`,
    least !== null && `at least ${least} in an order`, most !== null && `at most ${most} in an order`,
  ].filter(Boolean).join(' · ');
}

function Variants({ product }: Readonly<{ product: Product }>) {
  const tracked = yes(product.record, 'trackStock');
  return (
    <ScrollBox label="Variants">
      <Table size="small" aria-label="Variants">
        <TableHead><TableRow><TableCell>Variant</TableCell><TableCell>SKU</TableCell><TableCell>Parcel</TableCell><TableCell align="right">Price</TableCell><TableCell align="right">Cost</TableCell><TableCell align="right">In stock</TableCell></TableRow></TableHead>
        <TableBody>
          {product.variants.map((v) => (
            <TableRow key={v.id} sx={v.active ? undefined : { '& td': { color: 'text.secondary' } }}>
              <TableCell><Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}><Photo id={v.image} size={28} /><span>{v.label || text(product.record, 'name')}{!v.active && ' (not on sale)'}{shelfOf(v) && <Typography variant="caption" color={v.expired ? 'error' : 'text.secondary'} component="div">{shelfOf(v)}</Typography>}</span></Stack></TableCell>
              <TableCell>{v.sku}{v.barcode && <Typography variant="caption" color="text.secondary" component="div">{v.barcode}</Typography>}</TableCell>
              <TableCell>{parcelOf(v)}</TableCell>
              <TableCell align="right">{formatMoney(v.price)}{v.compareAtPrice !== null && <Typography variant="caption" color="text.secondary" component="s" sx={{ ml: 0.75 }}>{formatMoney(v.compareAtPrice)}</Typography>}</TableCell>
              <TableCell align="right">{formatMoney(v.cost)}</TableCell>
              <TableCell align="right">{tracked ? v.stock : 'Not tracked'}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

function PairList({ title, pairs }: Readonly<{ title: string; pairs: Pair[] }>) {
  return pairs.length ? <Facts title={title} items={pairs.map((p) => [p.name, p.value])} columns={1} /> : null;
}

function Texts({ product }: Readonly<{ product: Product }>) {
  const { record, content } = product;
  const parts: Array<[string, string]> = [['In short', text(record, 'shortDescription')], ['Description', plainTextOf(text(record, 'description'))], ['How to use it', content.howToUse], ['Care', content.care]];
  const written = parts.filter(([, value]) => value);
  const empty = !written.length && !content.highlights.length && !content.specifications.length && !content.questions.length;
  if (empty) return <Empty>No texts yet. Edit the product to write them, or let the AI write a first version.</Empty>;
  return (
    <Stack spacing={1.5}>
      {written.map(([title, value]) => <Card key={title} title={title}><Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{value}</Typography></Card>)}
      {content.highlights.length > 0 && <Card title="Highlights"><Box component="ul" sx={{ m: 0, pl: 2.5 }}>{content.highlights.map((h) => <Typography key={h} component="li" variant="body2">{h}</Typography>)}</Box></Card>}
      <PairList title="Facts" pairs={content.specifications} />
      <PairList title="Questions and answers" pairs={content.questions} />
    </Stack>
  );
}

/** What the product has and still needs before it goes on sale. */
function Checks({ checks }: Readonly<{ checks: Product['checks'] }>) {
  return (
    <Card title="Ready to sell">
      <Stack component="ul" spacing={0.5} sx={{ listStyle: 'none', m: 0, p: 0 }}>
        {checks.map((c) => (
          <Stack component="li" key={c.id} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            {c.ok ? <CheckCircle fontSize="small" color="success" titleAccess="Done" /> : <ErrorOutline fontSize="small" color={c.needed ? 'error' : 'disabled'} titleAccess="Missing" />}
            <Typography variant="body2">{c.label}{!c.ok && !c.needed && ' (a good idea)'}</Typography>
          </Stack>
        ))}
      </Stack>
    </Card>
  );
}

function Photos({ product }: Readonly<{ product: Product }>) {
  const { org } = useShop();
  const photos = photosOf(product.record);
  if (!photos.length) return <Empty>No photos yet.</Empty>;
  return (
    <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
      {photos.map((p) => <Box key={p.id} component="img" src={fileUrl(org, p.id)} alt={p.name} loading="lazy" sx={{ width: 160, height: 160, objectFit: 'cover', borderRadius: 1, border: 1, borderColor: 'divider' }} />)}
    </Stack>
  );
}

/** The last 30 days of the product: who looked, what sold, what came and went, and who changed what. */
function Activity({ id }: Readonly<{ id: string }>) {
  const { api } = useShop();
  const state = useApi<Days>(`${api}/products/${id}/activity`);
  return (
    <Loaded state={state}>
      {({ days, changes, views, units, sales, in: came, out, rate }) => {
        const chart = (key: 'views' | 'units', title: string, label: string) => (
          <SpecChart spec={{ id: key, title, description: 'The last 30 days', type: 'line', axis: 'date', format: 'number', labels: days.map((d) => d.day), series: [{ key, label, data: days.map((d) => d[key]) }] }} height={180} />
        );
        return (
          <Stack spacing={1.5}>
            <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))', gap: 1 }}>
              <StatTile label="Opened in the shop" value={views} />
              <StatTile label="Pieces sold" value={units} hint={`${rate} for every 100 times it was opened`} />
              <StatTile label="Sales" value={formatMoney(sales)} />
              <StatTile label="Came in" value={came} />
              <StatTile label="Went out" value={out} />
            </Box>
            <Card>{chart('views', 'Opened per day', 'Opened')}</Card>
            <Card>{chart('units', 'Sold per day', 'Pieces')}</Card>
            <Card title="What was changed">
              {changes.length === 0 && <Empty>Nothing was changed lately.</Empty>}
              <Stack component="ol" spacing={1} sx={{ listStyle: 'none', m: 0, p: 0 }}>
                {changes.map((c, i) => (
                  <Box component="li" key={`${c.at}-${i}`}>
                    <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{c.what.join(', ')}</Typography>
                    <Typography variant="caption" color="text.secondary">{formatDateTime(c.at)} · {c.by}</Typography>
                  </Box>
                ))}
              </Stack>
            </Card>
          </Stack>
        );
      }}
    </Loaded>
  );
}

function Movements({ id }: Readonly<{ id: string }>) {
  const module = usePortal().definition.modules.find((m) => m.id === 'stock-movements')!;
  const filters = useMemo<ColumnFilter[]>(() => [{ field: 'product', op: 'eq', value: id }], [id]);
  return <ModuleDataTable module={module} tableId="ecomm-product-movements" externalFilters={filters} searchPlaceholder="Search SKU, note or order" emptyText="Nothing moved yet." />;
}

export function ProductView({ id }: Readonly<{ id: string }>) {
  const { org, api, manager } = useShop();
  const { base, go } = useSection('products');
  const confirm = useConfirm();
  const types = useChoices('products', 'productType');
  const state = useApi<Product>(`${api}/products/${encodeURIComponent(id)}`);
  const [open, setOpen] = useState<'stock' | 'labels' | null>(null);
  const product = state.data;
  if (!product) return <DetailPage backTo={base} backLabel="Products" hero={null} loading={!state.error} error={state.error} onRetry={state.reload} />;
  const { record, recent } = product;
  const name = text(record, 'name');
  const status = text(record, 'status');
  const first = photosOf(record)[0];
  const goods = product.variants.map((v) => ({ ...v, variant: v.id, name }));

  const move = async (to: string, done: string) => {
    // This route answers for every product; a refusal comes inside the answer.
    const worked = await act(async () => {
      const { results } = await request<{ results: Array<{ ok: boolean; error?: string }> }>(`${api}/products/status`, { method: 'POST', body: { ids: [record.id], status: to } });
      if (!results[0]!.ok) throw new Error(results[0]!.error);
    }, done);
    if (worked) state.reload();
  };
  const copy = () => act(async () => {
    const made = await request<Product>(`${api}/products/${record.id}/duplicate`, { method: 'POST' });
    go(`/${made.record.id}/edit`);
  }, 'A copy was made as a draft.');
  const remove = async () => {
    if (!await confirm({ title: `Delete ${name}?`, message: 'It leaves the shop. Orders that have it keep it. Archive it instead to keep its page.', confirmLabel: 'Delete', destructive: true })) return;
    if (await act(() => request(`${api}/products/${record.id}`, { method: 'DELETE' }), 'The product was deleted.')) go('', true);
  };

  return (
    <DetailPage backTo={base} backLabel="Products" tabsLabel="Product" hero={(
      <DetailHero title={name} subtitle={[text(record, 'sku'), types.label(record.values.productType)].filter(Boolean).join(' · ')} avatar={first && fileUrl(org, first.id)}
        tags={(record.values.tags ?? []) as string[]}
        chips={<><ChoiceChip module="products" field="status" value={status} /><ChoiceChip module="products" field="stockStatus" value={record.values.stockStatus} /></>}
        actions={<>
          <ActionButton label="Edit" onClick={() => go(`/${record.id}/edit`)} />
          {status === 'active'
            ? <ActionButton label="Take off sale" onClick={() => void move('draft', 'The product is off sale.')} />
            : <ActionButton label="Put on sale" onClick={() => void move('active', 'The product is on sale.')} />}
          <ActionButton label="Change stock" onClick={() => setOpen('stock')} />
          <ActionButton label="Print labels" onClick={() => setOpen('labels')} />
          <ActionButton label="Make a copy" onClick={() => void copy()} />
          {status !== 'archived' && <ActionButton label="Archive" onClick={() => void move('archived', 'The product was archived.')} />}
          {manager && <ActionButton label="Delete" onClick={() => void remove()} />}
        </>}
        stats={<>
          <StatTile label="Price from" value={formatMoney(num(record, 'price'))} />
          <StatTile label="In stock" value={num(record, 'stock')} hint={`Low at ${product.lowStockAt}`} />
          <StatTile label="Sold" value={num(record, 'sold')} />
          {recent && <StatTile label="Last 30 days" value={formatMoney(recent.sales)} hint={`${recent.units} pieces in ${recent.orders} orders`} />}
          <StatTile label="Rating" value={num(record, 'reviewCount') ? `${num(record, 'rating')} of 5` : 'None yet'} hint={`${num(record, 'reviewCount')} reviews`} />
        </>} />
    )} tabs={[
      { value: 'variants', label: 'Variants', count: product.variants.length, content: <Variants product={product} /> },
      { value: 'photos', label: 'Photos', count: photosOf(record).length, content: <Photos product={product} /> },
      { value: 'texts', label: 'Texts', content: <Texts product={product} /> },
      { value: 'activity', label: 'Activity', content: <Activity id={record.id} /> },
      { value: 'movements', label: 'Stock movements', content: <Movements id={record.id} /> },
    ]} side={<>
      <Checks checks={product.checks} />
      <Facts title="About" columns={1} items={[
        ['Category', record.refs?.category?.title], ['Brand', record.refs?.brand?.title], ['Tax', record.refs?.taxRate?.title], ['Tax code', text(record, 'taxCode')], ['Warehouse', product.warehouseName],
        ['Web address', text(record, 'slug')], ['Can be returned', yes(record, 'returnable') ? 'Yes' : 'No'], ['Sold when out of stock', yes(record, 'allowBackorder') ? 'Yes' : 'No'], ['Badge', text(record, 'badge')],
        ['Filters', product.facets.flatMap((f) => f.values).join(', ')],
      ]} />
    </>}>
      {open === 'stock' && <AdjustStock start={goods} onSaved={state.reload} onClose={() => setOpen(null)} />}
      {open === 'labels' && <ProductLabels goods={goods} onClose={() => setOpen(null)} />}
    </DetailPage>
  );
}
