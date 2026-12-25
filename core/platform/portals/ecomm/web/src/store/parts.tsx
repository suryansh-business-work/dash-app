/** Pieces the pages of the shop share: titles, prices, stars, product cards and plain text with headings and lists. */
import { ApiError, hiddenText, Loading, notifySuccess, Problem, StatusChip, t } from '@dashapp/platform-ui';
import Favorite from '@mui/icons-material/Favorite';
import FavoriteBorder from '@mui/icons-material/FavoriteBorder';
import ImageOutlined from '@mui/icons-material/ImageOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Rating from '@mui/material/Rating';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { useStore, type ProductCard } from './api.ts';

/** What makes a link of something: a page of the shop, or another website in a new tab. */
export const leading = (to: string) => (to.startsWith('/') ? { component: RouterLink, to } : { component: 'a', href: to, target: '_blank', rel: 'noopener noreferrer' });

export function Title({ children, text }: Readonly<{ children: ReactNode; text?: string | null }>) {
  return (
    <Box>
      <Typography variant="h1" sx={{ overflowWrap: 'anywhere' }}>{children}</Typography>
      {text && <Typography color="text.secondary" sx={{ mt: 0.5, whiteSpace: 'pre-line' }}>{text}</Typography>}
    </Box>
  );
}

/** Nothing is here, with a way on. */
export function Nothing({ title, text }: Readonly<{ title: string; text: string }>) {
  return (
    <Stack spacing={1.5} sx={{ alignItems: 'flex-start', py: 4 }}>
      <Title text={text}>{title}</Title>
      <Button component={RouterLink} to="/shop" variant="contained" color="inherit">{t('See all products')}</Button>
    </Stack>
  );
}

type State<T> = { data: T | null; error: Error | null; reload: () => void };

/** Loading, why it did not open, or the page. */
export function Shown<T>({ state, children }: Readonly<{ state: State<T>; children: (data: T) => ReactNode }>) {
  if (state.error instanceof ApiError && state.error.status === 404) return <Nothing title={t('Not here')} text={state.error.message} />;
  if (state.error) return <Problem error={state.error} retry={state.reload} />;
  return state.data ? <>{children(state.data)}</> : <Loading />;
}

/** Moves inside the shop. */
export function To({ to, children }: Readonly<{ to: string; children: ReactNode }>) {
  return <Link component={RouterLink} to={to}>{children}</Link>;
}

/** Words only a screen reader says. */
export function Said({ children }: Readonly<{ children: ReactNode }>) {
  return <Box component="span" sx={hiddenText}>{children}</Box>;
}

/** How much cheaper than before, in whole percent; 0 for not at all. */
export const percentOff = (price: number, before: number | null): number => (before && before > price ? Math.round((1 - price / before) * 100) : 0);

export function Price({ price, before, from, large }: Readonly<{ price: number; before: number | null; from?: boolean; large?: boolean }>) {
  const { money } = useStore();
  const off = percentOff(price, before);
  return (
    <Stack direction="row" sx={{ alignItems: 'baseline', flexWrap: 'wrap', columnGap: 1 }}>
      <Typography component="span" sx={{ fontWeight: 650, fontSize: large ? '1.5rem' : undefined }}>{from ? t('From {{price}}', { price: money(price) }) : money(price)}</Typography>
      {off > 0 && (
        <Typography component="span" variant="body2" color="text.secondary"><Said>{t('Before ')}</Said><s>{money(before!)}</s> {t('{{percent}}% off', { percent: off })}</Typography>
      )}
    </Stack>
  );
}

export function Stars({ rating, count }: Readonly<{ rating: number | null; count: number | null }>) {
  if (!count) return null;
  return (
    <Stack direction="row" sx={{ alignItems: 'center', gap: 0.5 }}>
      <Rating value={rating} precision={0.1} size="small" readOnly aria-label={t('{{rating}} of 5 stars', { rating: rating! })} />
      <Typography variant="caption" color="text.secondary">({count})</Typography>
    </Stack>
  );
}

/** A square photo, or an empty frame. */
export function Picture({ id, alt = '', size }: Readonly<{ id?: string | null; alt?: string; size?: number }>) {
  const { image } = useStore();
  const box = { width: size ?? '100%', aspectRatio: '1', flexShrink: 0, borderRadius: 1, bgcolor: 'action.hover', display: 'grid', placeItems: 'center', overflow: 'hidden' };
  if (!id) return <Box sx={{ ...box, color: 'text.disabled' }}><ImageOutlined /></Box>;
  return <Box sx={box}><Box component="img" src={image(id)} alt={alt} loading="lazy" sx={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }} /></Box>;
}

/** The heart that keeps a product for later. */
export function SaveButton({ slug, name }: Readonly<{ slug: string; name: string }>) {
  const { saved, toggleSaved } = useStore();
  const on = saved.includes(slug);
  return <IconButton aria-label={t('Save {{name}}', { name })} aria-pressed={on} onClick={() => toggleSaved(slug)}>{on ? <Favorite color="error" /> : <FavoriteBorder />}</IconButton>;
}

/** Puts something in the cart and says so. */
export function useAdd() {
  const { add, openCart } = useStore();
  return (variant: string, name: string, quantity = 1) => {
    add(variant, quantity);
    notifySuccess(t('{{name}} is in the cart.', { name }), { action: { label: t('Open the cart'), onClick: () => openCart(true) } });
  };
}

function Card({ product }: Readonly<{ product: ProductCard }>) {
  const add = useAdd();
  const { slug, name, variant, soldOut } = product;
  const page = `/item/${slug}`;
  return (
    <Paper component="li" variant="outlined" sx={{ p: 1.5, display: 'flex', flexDirection: 'column', gap: 0.75, minWidth: 0, position: 'relative' }}>
      <Picture id={product.image} />
      <Box sx={{ position: 'absolute', top: 16, right: 16, bgcolor: 'background.paper', borderRadius: '50%' }}><SaveButton slug={slug} name={name} /></Box>
      {product.badge && <Box sx={{ position: 'absolute', top: 20, left: 20 }}><StatusChip label={product.badge} tone="info" /></Box>}
      {product.brand && <Typography variant="caption" color="text.secondary">{product.brand}</Typography>}
      <Typography component="h3" variant="body1" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}><To to={page}>{name}</To></Typography>
      <Stars rating={product.rating} count={product.reviewCount} />
      <Price price={product.price} before={product.compareAtPrice} from={product.from} />
      <Box sx={{ mt: 'auto', pt: 0.5 }}>
        {soldOut && <StatusChip label={t('Sold out')} />}
        {!soldOut && variant && <Button variant="outlined" fullWidth onClick={() => add(variant, name)} aria-label={t('Add to cart: {{name}}', { name })}>{t('Add to cart')}</Button>}
        {!soldOut && !variant && <Button component={RouterLink} to={page} variant="outlined" fullWidth aria-label={t('Choose options: {{name}}', { name })}>{t('Choose options')}</Button>}
      </Box>
    </Paper>
  );
}

/** Products side by side, as many as fit. */
export function Cards({ products, label }: Readonly<{ products: readonly ProductCard[]; label: string }>) {
  return (
    <Box component="ul" aria-label={label} sx={{ listStyle: 'none', p: 0, m: 0, display: 'grid', gap: 1.5, gridTemplateColumns: { xs: 'repeat(2, minmax(0, 1fr))', sm: 'repeat(auto-fill, minmax(200px, 1fr))' } }}>
      {products.map((p) => <Card key={p.id} product={p} />)}
    </Box>
  );
}

/** Plain text as the shop typed it: an empty line starts a paragraph, `# ` a heading, `- ` a list item. */
export function Prose({ text }: Readonly<{ text: string | null }>) {
  const blocks = (text ?? '').replaceAll('\r\n', '\n').split(/\n{2,}/).map((b) => b.trim()).filter(Boolean);
  return (
    <Stack spacing={1.25}>
      {blocks.map((block, i) => {
        const key = `${i}-${block.slice(0, 20)}`;
        const lines = block.split('\n');
        if (lines.every((l) => l.startsWith('- '))) {
          return <Box key={key} component="ul" sx={{ m: 0, pl: 3 }}>{lines.map((l) => <Typography key={l} component="li">{l.slice(2)}</Typography>)}</Box>;
        }
        const mark = /^#+ /.exec(block);
        const rest = mark ? lines.slice(1) : lines;
        return (
          <Box key={key}>
            {mark && <Typography variant="h3" component="h3" sx={{ mb: 0.5 }}>{lines[0]!.slice(mark[0].length)}</Typography>}
            {rest.length > 0 && <Typography sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{rest.join('\n')}</Typography>}
          </Box>
        );
      })}
    </Stack>
  );
}

function Sum({ label, amount, strong }: Readonly<{ label: string; amount: string; strong?: boolean }>) {
  const weight = strong ? 650 : undefined;
  return (
    <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 2 }}>
      <Typography variant="body2" sx={{ fontWeight: weight }}>{label}</Typography>
      <Typography variant="body2" sx={{ fontWeight: weight, whiteSpace: 'nowrap' }}>{amount}</Typography>
    </Stack>
  );
}

type Money = {
  subtotal: number; total: number; discount?: number; onlineOff?: number; shipping?: number; shippingName?: string; fee?: number; tax?: number; pricesIncludeTax?: boolean; code?: string | null; creditUsed?: number; due?: number;
};
/** What an order costs, part by part. */
export function Sums({ of }: Readonly<{ of: Money }>) {
  const { money } = useStore();
  const { discount = 0, onlineOff = 0, shipping = 0, fee = 0, tax = 0, creditUsed = 0, due = 0 } = of;
  return (
    <Stack spacing={0.5}>
      <Sum label={t('Products')} amount={money(of.subtotal)} />
      {discount > 0 && <Sum label={of.code ? t('Discount ({{code}})', { code: of.code }) : t('Discount')} amount={`- ${money(discount)}`} />}
      {onlineOff > 0 && <Sum label={t('Discount for paying online')} amount={`- ${money(onlineOff)}`} />}
      {of.shippingName && <Sum label={of.shippingName} amount={shipping > 0 ? money(shipping) : t('Free')} />}
      {fee > 0 && <Sum label={t('Pay-on-delivery fee')} amount={money(fee)} />}
      {tax > 0 && !of.pricesIncludeTax && <Sum label={t('Tax')} amount={money(tax)} />}
      <Sum label={t('Total')} amount={money(of.total)} strong />
      {creditUsed > 0 && <><Sum label={t('Store credit')} amount={`- ${money(creditUsed)}`} /><Sum label={t('Still to pay')} amount={money(due)} strong /></>}
      {tax > 0 && of.pricesIncludeTax && <Typography variant="caption" color="text.secondary">{t('Includes {{tax}} tax', { tax: money(tax) })}</Typography>}
    </Stack>
  );
}

/** A sentence with something in it that is more than text, such as a link: it stands where the text says `{{it}}`. */
export function With({ text, it }: Readonly<{ text: string; it: ReactNode }>) {
  const [before, after] = text.split('{{it}}');
  return <>{before}{it}{after}</>;
}
