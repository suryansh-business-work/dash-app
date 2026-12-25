/** The cart: what is in it, what it costs now, a coupon, and what keeps it from being ordered. */
import { Card, Loading, Problem, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { Link as RouterLink, useNavigate, useSearchParams } from 'react-router-dom';
import { Field } from '../common.tsx';
import { post, useStore, type Quote } from './api.ts';
import { CartLines, FreeDelivery, ToCheckout } from './CartDrawer.tsx';
import { useForm, useQuote } from './forms.tsx';
import { useTitle } from './head.ts';
import { Nothing, Sums, Title, With } from './parts.tsx';
import type { Want } from './stored.ts';

/** A coupon to try, or the one that counts. */
function Coupon({ quote }: Readonly<{ quote: Quote }>) {
  const { coupon, setCoupon } = useStore();
  const [typed, setTyped] = useState(coupon);
  if (quote.coupon) {
    return (
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
        <Typography variant="body2" sx={{ flexGrow: 1 }}><With text={t('Coupon {{it}} is used.')} it={<strong>{quote.coupon}</strong>} /></Typography>
        <Button size="small" onClick={() => { setCoupon(''); setTyped(''); }}>{t('Remove the coupon')}</Button>
      </Stack>
    );
  }
  return (
    <Box component="form" noValidate onSubmit={(event) => { event.preventDefault(); setCoupon(typed.trim()); }}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
        <Field label={t('Coupon code')} value={typed} onChange={setTyped} error={quote.couponProblem} />
        <Button type="submit" variant="outlined">{t('Use')}</Button>
      </Stack>
    </Box>
  );
}

/** A reminder's link: what was left behind comes back into the cart. */
function Restore({ token }: Readonly<{ token: string }>) {
  const { api, refill, setCoupon } = useStore();
  const navigate = useNavigate();
  const [gone, setGone] = useState(false);
  useEffect(() => {
    let current = true;
    post<{ lines: Want[]; coupon: string }>(`${api}/cart/restore`, { token }).then(({ lines, coupon }) => {
      if (!current) return;
      refill(lines);
      if (coupon) setCoupon(coupon);
      void navigate('/cart', { replace: true });
    }, () => { if (current) setGone(true); });
    return () => { current = false; };
  }, [api, token]);
  return gone ? <Nothing title={t('This cart is no longer there')} text={t('It was ordered already, or the link is old.')} /> : <Loading />;
}

/** The other link of a reminder: no more of them. */
function Stop({ token }: Readonly<{ token: string }>) {
  const { api, facts } = useStore();
  const [done, setDone] = useState(false);
  const form = useForm();
  if (done) return <Nothing title={t('No more reminders')} text={t('{{name}} will not write to you about carts again.', { name: facts.name })} />;
  return (
    <Box component="form" onSubmit={form.submit(async () => { await post(`${api}/cart/stop`, { token }); setDone(true); })}>
      <Stack spacing={1.5} sx={{ alignItems: 'flex-start' }}>
        <Title text={t('You get no more emails about products you left in your cart. Emails about your orders still come.')}>{t('Stop the reminders?')}</Title>
        <Button type="submit" variant="contained" color="inherit" disabled={form.busy}>{t('Stop the reminders')}</Button>
        {form.problem}
      </Stack>
    </Box>
  );
}

export function CartPage() {
  const [query] = useSearchParams();
  const restore = query.get('restore');
  const stop = query.get('stop');
  if (restore) return <Restore token={restore} />;
  return stop ? <Stop token={stop} /> : <Cart />;
}

function Cart() {
  const { cart, account } = useStore();
  const { quote, error, fresh, reload } = useQuote();
  useTitle(t('Cart'), { hidden: true });
  if (!cart.length) return <Nothing title={t('Your cart is empty')} text={account ? t('What you put in it is there on your other devices too.') : t('What you put in it stays here, on this device.')} />;
  return (
    <Stack spacing={2}>
      <Title>{t('Cart')}</Title>
      {error && <Problem error={error} retry={reload} />}
      {!quote && !error && <Loading />}
      {quote && (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 1fr) 340px' }, alignItems: 'start' }}>
          <CartLines quote={quote} />
          <Card title={t('Total')}>
            <Stack spacing={2} aria-busy={!fresh}>
              <FreeDelivery of={quote.freeDelivery} />
              <Coupon quote={quote} />
              <Sums of={{ ...quote, code: quote.coupon }} />
              <Typography variant="caption" color="text.secondary">{t('Delivery is added once you enter your address.')}</Typography>
              <ToCheckout quote={quote} fresh={fresh} />
              <Button component={RouterLink} to="/shop">{t('Keep looking')}</Button>
            </Stack>
          </Card>
        </Box>
      )}
    </Stack>
  );
}
