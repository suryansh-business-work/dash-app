/** Paying an order online: the way to the gateway's own page and back from it. What became of the payment only the shop says; the address the gateway sends somebody back to proves nothing. */
import { Card, errorMessage, formatDateTime, Loading, notifyError, Problem, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { browser, post, useStore, type Order, type PayState, type Proof } from './api.ts';
import { useAgain } from './forms.tsx';
import { useTitle } from './head.ts';
import { Nothing, Title, To, With } from './parts.tsx';

/** The payment may still change by itself. */
const MOVES = ['waiting', 'open', 'checking'];

/** What shows that the order is the shopper's: this browser's key, what they proved it with before, or their account. */
function useProof(number: string): Proof | null {
  const { account, orders, paying } = useStore();
  const own = orders.find((o) => o.number === number);
  if (own) return { order: number, key: own.key };
  if (paying?.order === number) return paying;
  return account && { order: number };
}

function Paying({ proof, back }: Readonly<{ proof: Proof; back: boolean }>) {
  const { api, money, refill } = useStore();
  const navigate = useNavigate();
  const [state, setState] = useState<PayState | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [busy, setBusy] = useState(false);
  // Somebody who is back from the gateway is not sent there again by itself.
  const leave = useRef(!back);
  const body = JSON.stringify({ proof });
  const tell = useCallback((next: PayState) => { setState(next); setError(null); }, []);

  const open = useCallback(() => post<PayState>(`${api}/orders/pay`, JSON.parse(body)).then(tell, setError), [api, body, tell]);
  const look = useCallback((returned: boolean) => post<PayState>(`${api}/orders/pay/state`, { ...JSON.parse(body) as object, ...(returned && { back: true }) }).then(tell, setError), [api, body, tell]);
  useEffect(() => void (back ? look(true) : open()), [back, look, open]);
  useAgain(!!state && !error && MOVES.includes(state.status), () => look(false));

  const url = state?.url ?? null;
  useEffect(() => {
    if (url && leave.current) {
      leave.current = false;
      browser.leave(url);
    }
  }, [url]);
  const paid = state?.status === 'paid';
  const track = `/track?order=${encodeURIComponent(proof.order)}`;
  useEffect(() => { if (paid) void navigate(`${track}&new=1`, { replace: true }); }, [paid, navigate, track]);

  const seeOrder = <To to={track}>{t('See the order')}</To>;
  if (error) return <Stack spacing={1.5}><Problem error={error} retry={() => void (state ? look(false) : open())} />{seeOrder}</Stack>;
  if (!state || paid) return <Loading />;

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    await work().catch((failed: unknown) => notifyError(errorMessage(failed)));
    setBusy(false);
  };
  const again = () => run(() => { leave.current = true; return open(); });
  const stop = () => run(async () => tell(await post<PayState>(`${api}/orders/pay/stop`, JSON.parse(body))));
  const toCart = () => run(async () => {
    const order = await post<Order>(`${api}/orders/find`, proof);
    refill(order.lines.map(({ variant, quantity }) => ({ variant, quantity })));
    await navigate('/cart');
  });

  const { status, due, refused, until, waits } = state;
  const cancelled = status === 'cancelled';
  return (
    <Card>
      <Stack spacing={2} sx={{ alignItems: 'flex-start' }} aria-busy={busy}>
        <Typography role="status">
          {status === 'waiting' && t('The page to pay on is being opened…')}
          {status === 'open' && t('No payment has arrived yet. If you just paid, wait a moment: this page changes by itself.')}
          {status === 'checking' && t('Your payment is being checked. You can close this page: the shop writes to you.')}
          {status === 'failed' && t('The payment did not work, and nothing was taken. You can try again.')}
          {status === 'ended' && t('The page to pay on is closed, and nothing was paid.')}
          {status === 'none' && t('This order is not paid yet.')}
          {cancelled && t('The order was cancelled because it was not paid. Nothing was taken.')}
        </Typography>
        {status === 'open' && refused && <Alert severity="warning">{t('The last try did not work. You can try again, also in another way.')}</Alert>}
        {due > 0 && !cancelled && <Typography sx={{ fontWeight: 600 }}>{t('To pay: {{due}}', { due: money(due) })}</Typography>}
        {waits && until && <Typography variant="body2" color="text.secondary">{t('The products are kept for you until {{until}}.', { until: formatDateTime(until) })}</Typography>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          {url && <Button component="a" href={url} variant="contained" color="inherit">{t('Go to the payment')}</Button>}
          {['failed', 'ended', 'none'].includes(status) && <Button variant="contained" color="inherit" disabled={busy} onClick={() => void again()}>{t('Pay now')}</Button>}
          {waits && status !== 'checking' && <Button color="error" disabled={busy} onClick={() => void stop()}>{t('I do not want to pay')}</Button>}
          {cancelled && <Button variant="contained" color="inherit" disabled={busy} onClick={() => void toCart()}>{t('Put the products back in the cart')}</Button>}
        </Stack>
        {seeOrder}
      </Stack>
    </Card>
  );
}

export function PayPage() {
  const [query] = useSearchParams();
  const { asking } = useStore();
  const number = query.get('order') ?? '';
  const proof = useProof(number);
  useTitle(number ? t('Pay order {{number}}', { number }) : t('Pay an order'), { hidden: true });
  if (asking) return <Loading />;
  if (!number) return <Nothing title={t('Nothing to pay')} text={t('Open the link in your email, or look your order up.')} />;
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      <Title>{t('Pay order {{number}}', { number })}</Title>
      {proof
        ? <Paying key={number} proof={proof} back={query.get('back') === '1'} />
        : <Typography><With text={t('This device does not know the order. {{it}} with your email and phone number, and pay it there.')} it={<To to={`/track?order=${encodeURIComponent(number)}`}>{t('Look it up')}</To>} /></Typography>}
    </Stack>
  );
}
