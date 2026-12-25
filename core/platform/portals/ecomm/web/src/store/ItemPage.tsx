/** One product: photos, variants, whether it can be delivered, everything the shop says about it, and what others think. */
import { Card, formatDate, formatDateTime, KeyValues, StatusChip, t, tn, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Breadcrumbs from '@mui/material/Breadcrumbs';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Pagination from '@mui/material/Pagination';
import Rating from '@mui/material/Rating';
import Stack from '@mui/material/Stack';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type ReactNode } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import type { Pair } from '../api.ts';
import { Field } from '../common.tsx';
import { post, useStore, type DeliveryAnswer, type Item, type ItemVariant, type Listing, type Reviews } from './api.ts';
import { Quantity, useForm } from './forms.tsx';
import { SubscribeCard } from './Subscriptions.tsx';
import { useFacts, useTitle } from './head.ts';
import { Cards, Picture, Price, Prose, SaveButton, Shown, Stars, Title, To, useAdd, With } from './parts.tsx';

function Film({ video, name }: Readonly<{ video: NonNullable<Item['video']>; name: string }>) {
  const title = t('Video of {{name}}', { name });
  const look = { width: '100%', aspectRatio: '1', border: 0, borderRadius: 1, bgcolor: 'action.hover' };
  if (video.kind === 'file') return <Box component="video" controls playsInline preload="metadata" aria-label={title} src={video.src} sx={look} />;
  return <Box component="iframe" title={title} src={video.src} allow="encrypted-media; fullscreen; picture-in-picture" referrerPolicy="strict-origin-when-cross-origin" sx={look} />;
}

function Gallery({ images, video, name }: Readonly<{ images: string[]; video: Item['video']; name: string }>) {
  /** The photo that is shown; the video comes after the last one. */
  const [at, setAt] = useState(0);
  const film = video && at === images.length;
  return (
    <Stack spacing={1}>
      {film ? <Film video={video} name={name} /> : <Picture id={images[at]} alt={name} />}
      {images.length + (video ? 1 : 0) > 1 && (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {images.map((id, i) => (
            <Button key={id} aria-label={t('Photo {{value}} of {{count}}', { value: i + 1, count: images.length })} aria-pressed={i === at} onClick={() => setAt(i)} sx={{ p: 0.25, minWidth: 0, border: 2, borderColor: i === at ? 'primary.main' : 'transparent' }}>
              <Picture id={id} size={60} />
            </Button>
          ))}
          {video && <Button variant="outlined" color="inherit" aria-pressed={!!film} onClick={() => setAt(images.length)} sx={{ minHeight: 64 }}>{t('Video')}</Button>}
        </Stack>
      )}
    </Stack>
  );
}

/** One row of choices for every option (size, colour). A value leads to the variant that has it and is most like the one chosen. */
function Options({ item, variant, onChoose }: Readonly<{ item: Item; variant: ItemVariant; onChoose: (variant: ItemVariant) => void }>) {
  const nearest = (at: number, value: string) => {
    const all = item.variants.filter((v) => v.options[at] === value);
    const alike = (v: ItemVariant) => v.options.filter((o, i) => o === variant.options[i]).length;
    return all.toSorted((a, b) => alike(b) - alike(a) || Number(a.soldOut) - Number(b.soldOut))[0];
  };
  return (
    <Stack spacing={1.5}>
      {item.options.map((o, at) => (
        <Box key={o.name}>
          <Typography variant="body2" sx={{ mb: 0.5 }}>{o.name}: <strong>{variant.options[at]}</strong></Typography>
          <ToggleButtonGroup exclusive size="small" aria-label={o.name} value={variant.options[at]} sx={{ flexWrap: 'wrap' }}>
            {o.values.filter((value) => nearest(at, value)).map((value) => (
              <ToggleButton key={value} value={value} onClick={() => onChoose(nearest(at, value)!)} sx={{ textTransform: 'none' }}>{value}</ToggleButton>
            ))}
          </ToggleButtonGroup>
        </Box>
      ))}
    </Stack>
  );
}

/** Leaves an email for something that is sold out. */
function TellMe({ variant }: Readonly<{ variant: ItemVariant }>) {
  const { api, contact } = useStore();
  const [email, setEmail] = useState(contact?.email ?? '');
  const [done, setDone] = useState(false);
  const form = useForm();
  if (done) return <Alert severity="success">{t('We will send one email to {{email}} when it is back.', { email })}</Alert>;
  return (
    <Box component="form" noValidate aria-label={t('Tell me when it is back')} onSubmit={form.submit(async () => {
      await post(`${api}/alerts`, { variant: variant.id, email });
      setDone(true);
    })}>
      <Typography variant="body2" sx={{ mb: 1 }}>{t('Sold out. Leave your email and we tell you once when it is back.')}</Typography>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
        <Field label={t('Email')} type="email" value={email} onChange={setEmail} error={form.errors.email} />
        <Button type="submit" variant="outlined" disabled={form.busy}>{t('Tell me')}</Button>
      </Stack>
      {form.problem}
    </Box>
  );
}

/** Does the shop deliver there, for how much, and can it be paid at the door? */
function Delivery({ variant }: Readonly<{ variant: ItemVariant }>) {
  const { api, contact, money } = useStore();
  const [postalCode, setPostal] = useState(contact?.delivery.postalCode ?? '');
  const [country, setCountry] = useState(contact?.delivery.country ?? '');
  const [answer, setAnswer] = useState<DeliveryAnswer | null>(null);
  const form = useForm();
  return (
    <Card title={t('Delivery')}>
      <Box component="form" noValidate aria-label={t('Delivery to you')} onSubmit={form.submit(async () => setAnswer(await post<DeliveryAnswer>(`${api}/delivery`, { postalCode, country, variant: variant.id })))}>
        <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
          <Field label={t('Postal code')} value={postalCode} onChange={setPostal} error={form.errors.postalCode} />
          <Field label={t('Country')} value={country} onChange={setCountry} />
          <Button type="submit" variant="outlined" disabled={form.busy}>{t('Check')}</Button>
        </Stack>
        {form.problem}
      </Box>
      <Box role="status">
        {answer && !answer.delivers && <Typography variant="body2" sx={{ mt: 1 }}>{t('The shop does not deliver there.')}</Typography>}
        {answer?.delivers && (
          <Stack spacing={0.5} sx={{ mt: 1 }}>
            {answer.rates.length === 0 && <Typography variant="body2">{t('The shop delivers there.')}</Typography>}
            {answer.rates.map((r) => <Typography key={r.id} variant="body2">{r.name}: {r.amount > 0 ? money(r.amount) : t('free')}{r.deliveryTime && `, ${r.deliveryTime}`}</Typography>)}
            {answer.place && <Typography variant="body2">{answer.place}</Typography>}
            {answer.days && <Typography variant="body2">{tn(answer.days, 'It takes about {{count}} day.', 'It takes about {{count}} days.')}</Typography>}
            {answer.cod && <Typography variant="body2">{t('You can pay when it arrives.')}</Typography>}
          </Stack>
        )}
      </Box>
    </Card>
  );
}

function Buy({ item }: Readonly<{ item: Item }>) {
  const { facts } = useStore();
  const [variant, setVariant] = useState(() => item.variants.find((v) => !v.soldOut) ?? item.variants[0]!);
  const [wanted, setQuantity] = useState(1);
  // Another variant may have other limits.
  const { least } = variant;
  const most = Math.min(variant.left ?? variant.most, variant.most);
  const quantity = Math.max(least, Math.min(wanted, most));
  const add = useAdd();
  const navigate = useNavigate();
  const title = variant.label ? `${item.name} (${variant.label})` : item.name;
  const images = variant.image ? [variant.image, ...item.images.filter((i) => i !== variant.image)] : item.images;
  return (
    <Box sx={{ display: 'grid', gap: 3, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'repeat(2, minmax(0, 1fr))' } }}>
      <Gallery key={variant.image} images={images} video={item.video} name={item.name} />
      <Stack spacing={2}>
        {item.brand && <Typography variant="body2"><To to={`/shop?brand=${encodeURIComponent(item.brand.slug)}`}>{item.brand.name}</To></Typography>}
        {item.seller && <Typography variant="body2"><With text={t('Sold by {{it}}')} it={<To to={`/sellers/${encodeURIComponent(item.seller.slug)}`}>{item.seller.name}</To>} /></Typography>}
        <Title text={item.shortDescription}>{item.name}</Title>
        {item.badge && <Box><StatusChip label={item.badge} tone="info" /></Box>}
        <Stars rating={item.rating} count={item.reviewCount} />
        <Box>
          <Price price={variant.price} before={variant.compareAtPrice} large />
          <Typography variant="caption" color="text.secondary">{facts.pricesIncludeTax ? t('Tax included.') : t('Tax is added in the cart.')}</Typography>
        </Box>
        {item.options.length > 0 && <Options item={item} variant={variant} onChoose={setVariant} />}
        {variant.left !== null && <Typography color="warning.main">{t('Only {{left}} left.', { left: variant.left })}</Typography>}
        {least > 1 && <Typography variant="body2">{t('Sold from {{least}} pieces.', { least })}</Typography>}
        {variant.expiresOn && !variant.soldOut && <Typography variant="body2">{t('Best before {{expiresOn}}.', { expiresOn: formatDate(variant.expiresOn) })}</Typography>}
        {!variant.soldOut && (
          <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
            <Quantity label={t('Quantity')} value={quantity} least={least} most={most} onChange={setQuantity} />
            <Button variant="contained" color="inherit" onClick={() => add(variant.id, title, quantity)}>{t('Add to cart')}</Button>
            <Button variant="outlined" onClick={() => { add(variant.id, title, quantity); void navigate('/cart'); }}>{t('Buy now')}</Button>
            <SaveButton slug={item.slug} name={item.name} />
          </Stack>
        )}
        {variant.soldOut && (facts.alertsOn ? <TellMe key={variant.id} variant={variant} /> : <Box><StatusChip label={t('Sold out')} /></Box>)}
        {item.subscribe && !variant.soldOut && <SubscribeCard key={`again-${variant.id}`} item={item} offer={item.subscribe} variant={variant} quantity={quantity} />}
        <Delivery key={`at-${variant.id}`} variant={variant} />
        {facts.returnsOn && (
          <Typography variant="body2" color="text.secondary">
            {!item.returnable && t('This product cannot be sent back.')}
            {item.returnable && (item.returnDays > 0 ? tn(item.returnDays, 'You can send it back within {{count}} day.', 'You can send it back within {{count}} days.') : t('You can send it back.'))}
          </Typography>
        )}
        <Typography variant="caption" color="text.secondary">{t('Code {{sku}}', { sku: variant.sku })}</Typography>
      </Stack>
    </Box>
  );
}

function Part({ title, children }: Readonly<{ title: string; children: ReactNode }>) {
  return <Box component="section"><Typography variant="h2" sx={{ mb: 1 }}>{title}</Typography>{children}</Box>;
}

function About({ item }: Readonly<{ item: Item }>) {
  const { highlights, specifications, questions, howToUse, care } = item.content;
  const facts: Pair[] = [...item.facts, ...specifications];
  return (
    <>
      {highlights.length > 0 && <Part title={t('Highlights')}><Box component="ul" sx={{ m: 0, pl: 3 }}>{highlights.map((h) => <Typography key={h} component="li">{h}</Typography>)}</Box></Part>}
      {item.description && <Part title={t('About this product')}><Prose text={item.description} /></Part>}
      {facts.length > 0 && <Part title={t('Details')}><KeyValues items={facts.map((f) => [f.name, f.value])} /></Part>}
      {howToUse && <Part title={t('How to use it')}><Prose text={howToUse} /></Part>}
      {care && <Part title={t('Care')}><Prose text={care} /></Part>}
      {questions.length > 0 && (
        <Part title={t('Questions and answers')}>
          <Stack spacing={1}>{questions.map((q) => <Box key={q.name}><Typography sx={{ fontWeight: 600 }}>{q.name}</Typography><Typography>{q.value}</Typography></Box>)}</Stack>
        </Part>
      )}
    </>
  );
}

function Opinions({ item }: Readonly<{ item: Item }>) {
  const { api } = useStore();
  const [page, setPage] = useState(1);
  const state = useApi<Reviews>(`${api}/products/${encodeURIComponent(item.slug)}/reviews?page=${page}`);
  return (
    <Part title={t('Reviews')}>
      <Shown state={state}>
        {({ items, stars, total, pages }) => (total === 0
          ? <Typography color="text.secondary">{t('Nobody has reviewed this yet. Whoever bought it can do so from their order.')}</Typography>
          : (
            <Stack spacing={2}>
              <Stack spacing={0.5} sx={{ maxWidth: 320 }}>
                {[5, 4, 3, 2, 1].map((n) => (
                  <Stack key={n} direction="row" sx={{ gap: 1, alignItems: 'center' }}>
                    <Typography variant="caption" sx={{ width: 52 }}>{tn(n, '{{count}} star', '{{count}} stars')}</Typography>
                    <LinearProgress variant="determinate" value={((stars[n] ?? 0) / total) * 100} aria-label={t('{{value}} of {{total}} gave {{n}}', { value: stars[n] ?? 0, total, n })} sx={{ flexGrow: 1 }} />
                    <Typography variant="caption" sx={{ width: 28, textAlign: 'right' }}>{stars[n] ?? 0}</Typography>
                  </Stack>
                ))}
              </Stack>
              <Box component="ul" aria-label={t('Reviews')} sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 2 }}>
                {items.map((r) => (
                  <Box key={r.id} component="li">
                    <Rating value={r.rating} size="small" readOnly aria-label={t('{{rating}} of 5 stars', { rating: r.rating })} />
                    {r.comment && <Typography sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{r.comment}</Typography>}
                    <Typography variant="caption" color="text.secondary">{r.name} · {formatDateTime(r.at)}{r.verified && ` · ${t('Bought here')}`}</Typography>
                    {r.reply && <Typography variant="body2" sx={{ borderLeft: 2, borderColor: 'divider', pl: 1.5, mt: 0.5, whiteSpace: 'pre-line' }}>{t('The shop: {{reply}}', { reply: r.reply })}</Typography>}
                  </Box>
                ))}
              </Box>
              {pages > 1 && <Pagination count={pages} page={page} onChange={(_, next) => setPage(next)} />}
            </Stack>
          ))}
      </Shown>
    </Part>
  );
}

/** What the shopper looked at before this product, the last one first. Nothing while there is nothing, or it cannot be loaded. */
function LookedAt({ slug }: Readonly<{ slug: string }>) {
  const { api, seen, look } = useStore();
  // As it was when the page opened: looking at this product must not move the row.
  const [before] = useState(() => seen.filter((s) => s !== slug).slice(0, 12));
  const found = useApi<Listing>(before.length > 0 ? `${api}/products?${new URLSearchParams({ slugs: before.join(',') }).toString()}` : null).data;
  useEffect(() => look(slug), [look, slug]);
  const products = before.flatMap((s) => found?.items.filter((p) => p.slug === s) ?? []);
  return products.length > 0 && <Part title={t('You looked at')}><Cards products={products} label={t('You looked at')} /></Part>;
}

function ItemBody({ item }: Readonly<{ item: Item }>) {
  const { facts } = useStore();
  useTitle(item.seoTitle || item.name, { text: item.seoDescription || item.shortDescription, at: `/item/${item.slug}`, photo: item.images[0] });
  useFacts(item.structured);
  return (
    <Stack spacing={4}>
      <Breadcrumbs>
        <To to="/shop">{t('All products')}</To>
        {item.path.map((c) => <To key={c.slug} to={`/shop?category=${encodeURIComponent(c.slug)}`}>{c.name}</To>)}
        <Typography color="text.secondary">{item.name}</Typography>
      </Breadcrumbs>
      <Buy item={item} />
      <About item={item} />
      {facts.reviewsOn && <Opinions item={item} />}
      {item.related.length > 0 && <Part title={t('You may also like')}><Cards products={item.related} label={t('You may also like')} /></Part>}
      <LookedAt slug={item.slug} />
    </Stack>
  );
}

function ItemOf({ slug }: Readonly<{ slug: string }>) {
  const { api } = useStore();
  const state = useApi<Item>(`${api}/products/${encodeURIComponent(slug)}`);
  return <Shown state={state}>{(item) => <ItemBody item={item} />}</Shown>;
}

export function ItemPage() {
  const slug = useParams().slug!;
  return <ItemOf key={slug} slug={slug} />;
}
