/** The cart at the side of the page, and the pieces it shares with the cart's own page. */
import { Loading, Problem, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Drawer from '@mui/material/Drawer';
import LinearProgress from '@mui/material/LinearProgress';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Link as RouterLink } from 'react-router-dom';
import { useStore, type CartLine, type Quote } from './api.ts';
import { Quantity, useQuote } from './forms.tsx';
import { Picture, To } from './parts.tsx';

function Line({ line, quantity }: Readonly<{ line: CartLine; quantity: number }>) {
  const { money, setQuantity } = useStore();
  const name = line.title ?? t('A product');
  return (
    <Paper component="li" variant="outlined" sx={{ p: 1.5, display: 'flex', gap: 1.5, alignItems: 'flex-start' }}>
      <Picture id={line.image} size={72} />
      <Box sx={{ flexGrow: 1, minWidth: 0 }}>
        <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{line.slug ? <To to={`/item/${line.slug}`}>{name}</To> : name}</Typography>
        {line.price !== undefined && <Typography variant="body2" color="text.secondary">{line.subscribed ? t('{{price}} each, {{percent}}% less with your subscription', { price: money(line.price), percent: line.subscribed }) : t('{{price}} each', { price: money(line.price) })}</Typography>}
        {line.problem && <Typography variant="body2" color="error">{line.problem}</Typography>}
        <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap', mt: 0.5 }}>
          {!!line.most && <Quantity label={t('Quantity of {{name}}', { name })} value={quantity} least={line.least} most={line.most} onChange={(n) => setQuantity(line.variant, n)} />}
          <Button size="small" onClick={() => setQuantity(line.variant, 0)} aria-label={t('Remove {{name}}', { name })}>{t('Remove')}</Button>
        </Stack>
      </Box>
      {line.total !== undefined && <Typography sx={{ fontWeight: 600, whiteSpace: 'nowrap' }}>{money(line.total)}</Typography>}
    </Paper>
  );
}

export function CartLines({ quote }: Readonly<{ quote: Quote }>) {
  const { cart } = useStore();
  return (
    <Box component="ul" aria-label={t('Products in the cart')} sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1 }}>
      {quote.lines.map((line) => {
        // A line that was just removed is not shown until the next answer.
        const want = cart.find((c) => c.variant === line.variant);
        return want && <Line key={line.variant} line={line} quantity={want.quantity} />;
      })}
    </Box>
  );
}

/** What is missing until delivery costs nothing. */
export function FreeDelivery({ of }: Readonly<{ of: Quote['freeDelivery'] }>) {
  const { money } = useStore();
  if (!of) return null;
  const left = money(of.left);
  const says = () => {
    if (of.left > 0) return of.everywhere ? t('{{left}} more and delivery is free.', { left }) : t('{{left}} more and delivery to some places is free.', { left });
    return of.everywhere ? t('Delivery is free.') : t('Delivery to some places is free.');
  };
  return (
    <Box>
      <Typography variant="body2" id="free-delivery">{says()}</Typography>
      <LinearProgress variant="determinate" color={of.left > 0 ? 'primary' : 'success'} value={Math.min(100, ((of.from - of.left) / of.from) * 100)} aria-labelledby="free-delivery" sx={{ mt: 0.5, borderRadius: 1 }} />
    </Box>
  );
}

/** The way to the checkout, or why there is none. */
export function ToCheckout({ quote, fresh }: Readonly<{ quote: Quote; fresh: boolean }>) {
  return (
    <>
      {quote.problem && <Alert severity="warning">{quote.problem}</Alert>}
      {quote.problem || !fresh
        ? <Button variant="contained" color="inherit" disabled>{t('Go to the checkout')}</Button>
        : <Button component={RouterLink} to="/checkout" variant="contained" color="inherit">{t('Go to the checkout')}</Button>}
    </>
  );
}

function Inside() {
  const { cart, money } = useStore();
  const { quote, error, fresh, reload } = useQuote();
  if (!cart.length) return <Typography color="text.secondary">{t('Your cart is empty.')}</Typography>;
  return (
    <>
      {error && <Problem error={error} retry={reload} />}
      {!quote && !error && <Loading />}
      {quote && (
        <Stack spacing={2} aria-busy={!fresh}>
          <FreeDelivery of={quote.freeDelivery} />
          <CartLines quote={quote} />
          <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 2 }}>
            <Typography sx={{ fontWeight: 650 }}>{t('Products')}</Typography>
            <Typography sx={{ fontWeight: 650 }}>{money(quote.subtotal)}</Typography>
          </Stack>
          <ToCheckout quote={quote} fresh={fresh} />
          <Button component={RouterLink} to="/cart" variant="outlined">{t('Open the cart')}</Button>
        </Stack>
      )}
    </>
  );
}

export function CartDrawer() {
  const { cartOpen, openCart } = useStore();
  const close = () => openCart(false);
  return (
    <Drawer open={cartOpen} anchor="right" onClose={close} slotProps={{ paper: { 'aria-label': t('Your cart'), sx: { width: 400, maxWidth: '92vw', p: 2 } } }}>
      {/* Every link in it leads to another page, which should then be seen. */}
      <Stack spacing={2} onClick={(e) => { if ((e.target as Element).closest('a')) close(); }}>
        <Typography variant="h2">{t('Your cart')}</Typography>
        <Inside />
        <Button onClick={close} color="inherit">{t('Keep looking')}</Button>
      </Stack>
    </Drawer>
  );
}
