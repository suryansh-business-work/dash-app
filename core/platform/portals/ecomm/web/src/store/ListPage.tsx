/** The products of the shop, of a category, a collection, a brand or a search, with filters and an order. Everything chosen is in the address. */
import { msg, t, tn, useApi } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Chip from '@mui/material/Chip';
import Drawer from '@mui/material/Drawer';
import FormControlLabel from '@mui/material/FormControlLabel';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type FormEvent } from 'react';
import { useSearchParams } from 'react-router-dom';
import { isAmount } from '../api.ts';
import { Choice, Field } from '../common.tsx';
import { listOf, useStore, type Facts, type Listing } from './api.ts';
import { useTitle } from './head.ts';
import { Cards, Shown, Title, To } from './parts.tsx';

const SORTS = [
  { value: 'new', label: msg('Newest') }, { value: 'popular', label: msg('Bestsellers') }, { value: 'price', label: msg('Price, low to high') },
  { value: 'price-desc', label: msg('Price, high to low') }, { value: 'rating', label: msg('Best rated') },
];

type Pair = [string, string];
const ownFilters = (query: URLSearchParams): Pair[] => {
  try {
    return JSON.parse(query.get('facets') ?? '[]') as Pair[];
  } catch {
    return [];
  }
};
const brandsOf = (query: URLSearchParams): string[] => (query.get('brand') ?? '').split(',').filter(Boolean);

/** What is chosen, in the address, and ways to change it. A change goes back to the first page. */
function useChosen() {
  const [query, setQuery] = useSearchParams();
  const put = (values: Record<string, string | null>) => setQuery((now) => {
    const next = new URLSearchParams(now);
    next.delete('page');
    for (const [key, value] of Object.entries(values)) {
      if (value) next.set(key, value);
      else next.delete(key);
    }
    return next;
  });
  const flip = <T,>(all: T[], one: T, same: (a: T) => boolean) => (all.some(same) ? all.filter((a) => !same(a)) : [...all, one]);
  const facets = ownFilters(query);
  return {
    query, put, facets, brands: brandsOf(query),
    flipBrand: (slug: string) => put({ brand: flip(brandsOf(query), slug, (b) => b === slug).join(',') }),
    flipFacet: (filter: string, value: string) => {
      const next = flip(facets, [filter, value] as Pair, ([f, v]) => f === filter && v === value);
      put({ facets: next.length ? JSON.stringify(next) : null });
    },
  };
}
type Chosen = ReturnType<typeof useChosen>;

function Checks({ title, options, on, onFlip }: Readonly<{ title: string; options: Array<{ value: string; label: string; count: number }>; on: (value: string) => boolean; onFlip: (value: string) => void }>) {
  if (!options.length) return null;
  return (
    <Box role="group" aria-label={title}>
      <Typography variant="h3" component="h2">{title}</Typography>
      <Stack sx={{ maxHeight: 260, overflowY: 'auto' }}>
        {options.map((o) => <FormControlLabel key={o.value} label={`${o.label} (${o.count})`} control={<Checkbox size="small" checked={on(o.value)} onChange={() => onFlip(o.value)} />} />)}
      </Stack>
    </Box>
  );
}

function PriceRange({ chosen, price }: Readonly<{ chosen: Chosen; price: Listing['price'] }>) {
  const { query, put } = chosen;
  const [min, setMin] = useState(query.get('min') ?? '');
  const [max, setMax] = useState(query.get('max') ?? '');
  const bad = [min, max].some((v) => v && !isAmount(v));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!bad) put({ min, max });
  };
  return (
    <Box component="form" onSubmit={submit} noValidate role="group" aria-label={t('Price')}>
      <Typography variant="h3" component="h2" sx={{ mb: 1 }}>{t('Price')}</Typography>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
        <Field label={t('From')} value={min} onChange={setMin} help={price.min === null ? undefined : t('from {{min}}', { min: price.min })} />
        <Field label={t('To')} value={max} onChange={setMax} help={price.max === null ? undefined : t('to {{max}}', { max: price.max })} />
      </Stack>
      {bad && <Typography variant="caption" color="error">{t('Enter amounts such as 120 or 99.50.')}</Typography>}
      <Button type="submit" variant="outlined" size="small" sx={{ mt: 1 }}>{t('Apply the price')}</Button>
    </Box>
  );
}

function Filters({ chosen, data }: Readonly<{ chosen: Chosen; data: Listing }>) {
  const { categories, reviewsOn } = useStore().facts;
  const { query, put, facets } = chosen;
  const here = categories.find((c) => c.slug === query.get('category'));
  const inside = categories.filter((c) => (here ? c.parent === here.id : !c.parent));
  const one = (key: string, value: string) => ({ on: query.get(key) === value, flip: () => put({ [key]: query.get(key) === value ? null : value }) });
  const switches = [
    { label: t('In stock'), ...one('stock', '1') }, { label: t('Reduced'), ...one('sale', '1') }, ...(reviewsOn ? [{ label: t('4 stars and more'), ...one('rating', '4') }] : []),
  ];
  return (
    <Stack spacing={2}>
      {inside.length > 0 && (
        <Stack component="nav" aria-label={t('Categories here')} spacing={0.5} sx={{ alignItems: 'flex-start' }}>
          <Typography variant="h3" component="h2">{t('Categories')}</Typography>
          {inside.map((c) => <To key={c.id} to={`/shop?category=${encodeURIComponent(c.slug)}`}>{c.name}</To>)}
        </Stack>
      )}
      <Stack role="group" aria-label={t('Show only')}>
        {switches.map((s) => <FormControlLabel key={s.label} label={s.label} control={<Checkbox size="small" checked={s.on} onChange={s.flip} />} />)}
      </Stack>
      <PriceRange key={`${query.get('min')}-${query.get('max')}`} chosen={chosen} price={data.price} />
      <Checks title={t('Brand')} options={data.brands} on={(v) => chosen.brands.includes(v)} onFlip={chosen.flipBrand} />
      <Checks title={t('Type')} options={data.types} on={(v) => query.get('type') === v} onFlip={(v) => one('type', v).flip()} />
      {data.filters.map((f) => (
        <Checks key={f.slug} title={f.name} options={f.values} on={(v) => facets.some(([slug, value]) => slug === f.slug && value === v)} onFlip={(v) => chosen.flipFacet(f.slug, v)} />
      ))}
    </Stack>
  );
}

/** Everything chosen, each with a way to drop it. */
function chips({ query, put, facets, brands, flipBrand, flipFacet }: Chosen, facts: Facts, money: (n: number) => string): Array<[string, () => void]> {
  const drop = (key: string) => () => put({ [key]: null });
  const amount = (key: string, word: string): Array<[string, () => void]> => (query.get(key) ? [[`${word} ${money(Number(query.get(key)))}`, drop(key)]] : []);
  const simple = [['stock', t('In stock')], ['sale', t('Reduced')], ['rating', t('4 stars and more')]].filter(([key]) => query.get(key!));
  const kind = query.get('type');
  return [
    ...brands.map((slug): [string, () => void] => [facts.brands.find((b) => b.slug === slug)?.name ?? slug, () => flipBrand(slug)]),
    ...(kind ? [[facts.productTypes.find((k) => k.value === kind)?.label ?? kind, drop('type')] as [string, () => void]] : []),
    ...amount('min', t('From')), ...amount('max', t('To')),
    ...simple.map(([key, label]): [string, () => void] => [label!, drop(key!)]),
    ...facets.map(([slug, value]): [string, () => void] => [value, () => flipFacet(slug, value)]),
  ];
}

export function ListPage() {
  const { api, facts, money } = useStore();
  const chosen = useChosen();
  const { query, put } = chosen;
  const [filtering, setFiltering] = useState(false);
  const state = useApi<Listing>(`${api}/products?${query.toString()}`);
  const words = query.get('q');
  const about = state.data?.about;
  const brand = chosen.brands.length === 1 && facts.brands.find((b) => b.slug === chosen.brands[0]);
  const name = words ? `"${words}"` : about?.name ?? (brand ? brand.name : t('All products'));
  const key = (['category', 'collection', 'brand'] as const).find((k) => query.get(k));
  useTitle(about?.seoTitle || name, { text: about?.seoDescription ?? about?.description, at: key ? listOf(key, query.get(key)!) : '/shop', hidden: !!words });
  const all = chips(chosen, facts, money);
  return (
    <Stack spacing={2}>
      <Title text={about?.description}>{name}</Title>
      <Shown state={state}>
        {(data) => (
          <Box sx={{ display: 'grid', gap: 3, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: '240px minmax(0, 1fr)' } }}>
            <Box component="aside" aria-label={t('Filters')} sx={{ display: { xs: 'none', md: 'block' } }}><Filters chosen={chosen} data={data} /></Box>
            <Stack spacing={2}>
              <Stack direction="row" sx={{ gap: 1.5, alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography role="status" sx={{ flexGrow: 1 }}>{tn(data.total, '{{count}} product', '{{count}} products')}</Typography>
                <Button variant="outlined" onClick={() => setFiltering(true)} sx={{ display: { md: 'none' } }}>{t('Filter')}</Button>
                <Box sx={{ width: 200 }}><Choice label={t('Sort by')} value={query.get('sort') ?? ''} onChange={(sort) => put({ sort })} options={SORTS.map((o) => ({ ...o, label: t(o.label) }))} empty={t('Recommended')} /></Box>
              </Stack>
              {all.length > 0 && (
                <Stack direction="row" role="group" aria-label={t('Chosen filters')} sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
                  {all.map(([label, drop], i) => <Chip key={`${i}-${label}`} label={label} onClick={drop} onDelete={drop} aria-label={t('Remove {{label}}', { label })} />)}
                  <Button size="small" onClick={() => put({ brand: null, type: null, min: null, max: null, stock: null, sale: null, rating: null, facets: null })}>{t('Clear all')}</Button>
                </Stack>
              )}
              {data.items.length > 0
                ? <Cards products={data.items} label={t('Products')} />
                : <Typography color="text.secondary" sx={{ py: 4 }}>{t('Nothing matches.')} {all.length > 0 ? t('Remove a filter to see more.') : t('Try other words or another category.')}</Typography>}
              {data.pages > 1 && (
                <Pagination count={data.pages} page={data.page} sx={{ alignSelf: 'center' }}
                  onChange={(_, page) => put({ page: String(page) })} />
              )}
            </Stack>
            {filtering && (
              <Drawer open anchor="right" onClose={() => setFiltering(false)} slotProps={{ paper: { 'aria-label': t('Filter the products'), sx: { width: 320, maxWidth: '90vw', p: 2 } } }}>
                <Filters chosen={chosen} data={data} />
                <Button variant="contained" color="inherit" onClick={() => setFiltering(false)} sx={{ mt: 2 }}>{t('Show the products')}</Button>
              </Drawer>
            )}
          </Box>
        )}
      </Shown>
    </Stack>
  );
}
