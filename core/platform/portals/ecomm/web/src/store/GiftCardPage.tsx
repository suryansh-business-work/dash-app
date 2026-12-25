/** Buying gift cards: how they look, how much is on them, who gets them and when. The code goes out by email once the shop has the money; paid online, that is at once. */
import { Card, errorMessage, FieldInput, Loading, notifyError, Problem, t, tn, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { isAmount } from '../api.ts';
import { Field, Row } from '../common.tsx';
import { browser, newKey, post, useStore, type GiftOffer, type GiftPay } from './api.ts';
import { Filled, Quantity, Trap, useAgain, useForm } from './forms.tsx';
import { onColour } from './Occasion.tsx';
import { useTitle } from './head.ts';
import { Nothing, Shown, Title, To } from './parts.tsx';

const OWN = 'own';
type Design = GiftOffer['designs'][number];
type Bought = { number: string; total: number; payNote: string; online: boolean };

/** The card as its receiver sees it. */
function Preview({ design, amount, message }: Readonly<{ design?: Design; amount: string; message: string }>) {
  const { facts, image } = useStore();
  return (
    <Box role="img" aria-label={t('Gift card of {{name}}: {{amount}}', { name: facts.name, amount })} sx={{ borderRadius: 2, overflow: 'hidden', border: 1, borderColor: 'divider', bgcolor: 'action.hover', ...onColour(design?.colour) }}>
      {design?.image && <Box component="img" src={image(design.image)} alt="" sx={{ width: '100%', aspectRatio: '1200 / 630', objectFit: 'cover', display: 'block' }} />}
      <Stack spacing={0.5} sx={{ p: 2 }}>
        <Typography variant="body2">{facts.name}</Typography>
        <Typography sx={{ fontSize: '1.75rem', fontWeight: 650 }}>{amount}</Typography>
        {message && <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{message}</Typography>}
      </Stack>
    </Box>
  );
}

function Buying({ offer, onBought }: Readonly<{ offer: GiftOffer; onBought: (done: Bought, key: string) => void }>) {
  const { api, account, contact, money } = useStore();
  const [card, setCard] = useState({
    design: offer.designs[0]?.id ?? '', amount: offer.amounts.length ? String(offer.amounts[0]) : OWN, own: '', quantity: 1, toName: '', toEmail: '', message: '',
    fromName: account?.name ?? contact?.name ?? '', fromEmail: account?.email ?? contact?.email ?? '', sendOn: '',
  });
  const [website, setWebsite] = useState('');
  // The same key for every try: however often the button is pressed, there is one purchase.
  const [key] = useState(newKey);
  const form = useForm();
  const part = (name: 'own' | 'toName' | 'toEmail' | 'message' | 'fromName' | 'fromEmail' | 'sendOn') => ({
    value: card[name], onChange: (value: unknown) => setCard((now) => ({ ...now, [name]: String(value) })), error: form.errors[name],
  });
  const own = card.amount === OWN;
  const amount = own ? card.own.trim() : card.amount;
  const shown = isAmount(amount) ? money(Number(amount)) : t('Choose an amount');
  const buy = form.submit(async () => {
    const { own: _own, design, sendOn, ...rest } = card;
    const done = await post<Bought>(`${api}/gift-cards`, { key, website, card: { ...rest, amount: isAmount(amount) ? amount : '0', design: design || null, sendOn: sendOn || null } });
    onBought(done, key);
  });
  return (
    <Box component="form" noValidate aria-label={t('Buy a gift card')} onSubmit={(event) => void buy(event)}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 1fr) 340px' }, alignItems: 'start' }}>
        <Stack spacing={2}>
          {offer.designs.length > 1 && (
            <Card title={t('How it looks')}>
              <RadioGroup row aria-label={t('How it looks')} name="design" value={card.design} onChange={(_, design) => setCard((now) => ({ ...now, design }))}>
                {offer.designs.map((d) => <FormControlLabel key={d.id} value={d.id} control={<Radio size="small" />} label={d.name} />)}
              </RadioGroup>
            </Card>
          )}
          <Card title={t('How much')}>
            <RadioGroup row aria-label={t('How much')} name="amount" value={card.amount} onChange={(_, next) => setCard((now) => ({ ...now, amount: next }))}>
              {offer.amounts.map((a) => <FormControlLabel key={a} value={String(a)} control={<Radio size="small" />} label={money(a)} />)}
              {offer.max > 0 && <FormControlLabel value={OWN} control={<Radio size="small" />} label={t('Another amount')} />}
            </RadioGroup>
            {own && <Box sx={{ maxWidth: 260, mt: 1 }}><Field label={t('Your amount')} {...part('own')} help={t('From {{min}} to {{max}}.', { min: money(offer.min), max: money(offer.max) })} /></Box>}
            {form.errors.amount && <Typography variant="body2" color="error">{form.errors.amount}</Typography>}
            {offer.most > 1 && (
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', mt: 1 }}>
                <Typography variant="body2">{t('How many')}</Typography>
                <Quantity label={t('Gift cards')} value={card.quantity} most={offer.most} onChange={(quantity) => setCard((now) => ({ ...now, quantity }))} />
              </Stack>
            )}
          </Card>
          <Card title={t('Who gets it')}>
            <Stack spacing={1.5}>
              <Row>
                <Field label={t('Their name')} {...part('toName')} />
                <Field label={t('Their email')} type="email" {...part('toEmail')} required help={t('The code is sent here.')} />
              </Row>
              <Field label={t('Your message')} {...part('message')} multiline />
              <Box sx={{ maxWidth: 260 }}><FieldInput field={{ key: 'sendOn', label: t('Send it on'), type: 'date', help: t('Left empty: as soon as it is paid.') }} {...part('sendOn')} /></Box>
            </Stack>
          </Card>
          <Card title={t('You')}>
            <Row>
              <Filled label={t('Your name')} fill="name" required {...part('fromName')} />
              <Filled label={t('Your email')} fill="email" type="email" required {...part('fromEmail')} />
            </Row>
            <Trap value={website} onChange={setWebsite} />
          </Card>
        </Stack>
        <Stack spacing={2}>
          <Preview design={offer.designs.find((d) => d.id === card.design)} amount={shown} message={card.message} />
          <Typography variant="body2" color="text.secondary">
            {offer.days > 0 ? tn(offer.days, 'It can be used for {{count}} day.', 'It can be used for {{count}} days.') : t('It can always be used.')} {t('Whoever gets it turns the code into store credit in their account.')}
          </Typography>
          {isAmount(amount) && card.quantity > 1 && <Typography sx={{ fontWeight: 650 }}>{t('Together {{value}}', { value: money(Number(amount) * card.quantity) })}</Typography>}
          {form.problem}
          <Button type="submit" variant="contained" color="inherit" disabled={form.busy}>{t('Order the gift card')}</Button>
        </Stack>
      </Box>
    </Box>
  );
}

/** The payment may still change by itself. */
const MOVES = ['waiting', 'open', 'checking'];

/** Paying on the gateway's own page, and what became of it: only the shop says that the money is there. */
function Paying({ purchase, back, onDone }: Readonly<{ purchase: string; back: boolean; onDone: () => void }>) {
  const { api, money } = useStore();
  const [state, setState] = useState<GiftPay | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [busy, setBusy] = useState(false);
  // Somebody who is back from the gateway is not sent there again by itself.
  const leave = useRef(!back);
  const tell = useCallback((next: GiftPay) => { setState(next); setError(null); }, []);
  const open = useCallback(() => post<GiftPay>(`${api}/gift-cards/pay`, { key: purchase }).then(tell), [api, purchase, tell]);
  const look = useCallback(() => post<GiftPay>(`${api}/gift-cards/pay/state`, { key: purchase }).then(tell, setError), [api, purchase, tell]);
  useEffect(() => { if (back) void look(); else open().catch(setError); }, [back, look, open]);
  useAgain(!!state && !error && MOVES.includes(state.status), look);
  const url = state?.url ?? null;
  useEffect(() => {
    if (url && leave.current) {
      leave.current = false;
      browser.leave(url);
    }
  }, [url]);
  if (error) return <Problem error={error} retry={() => void look()} />;
  if (!state) return <Loading />;

  const again = async () => {
    setBusy(true);
    leave.current = true;
    await open().catch((failed: unknown) => notifyError(errorMessage(failed)));
    setBusy(false);
  };
  const { status, number } = state;
  const total = money(state.total);
  if (status === 'paid') {
    return (
      <Stack spacing={2} sx={{ alignItems: 'flex-start' }}>
        <Title>{t('Thank you')}</Title>
        <Alert severity="success">{t('{{number}} is paid. The code goes out by email, now or on the day you chose.', { number })}</Alert>
        <Button variant="outlined" onClick={onDone}>{t('Buy another one')}</Button>
      </Stack>
    );
  }
  return (
    <Stack spacing={2}>
      <Title>{t('Pay for {{number}}', { number })}</Title>
      <Card>
        <Stack spacing={2} sx={{ alignItems: 'flex-start' }} aria-busy={busy}>
          <Typography role="status">
            {status === 'waiting' && t('The page to pay on is being opened…')}
            {status === 'open' && t('No payment has arrived yet. If you just paid, wait a moment: this page changes by itself.')}
            {status === 'checking' && t('Your payment is being checked. You can close this page: the code goes out by email.')}
            {status === 'failed' && t('The payment did not work, and nothing was taken. You can try again.')}
            {status === 'ended' && t('The page to pay on is closed, and nothing was paid.')}
            {status === 'none' && t('These gift cards are not paid yet.')}
            {status === 'cancelled' && t('The shop cancelled these gift cards.')}
          </Typography>
          {!['checking', 'cancelled'].includes(status) && <Typography sx={{ fontWeight: 600 }}>{t('To pay: {{due}}', { due: total })}</Typography>}
          {url && <Button component="a" href={url} variant="contained" color="inherit">{t('Go to the payment')}</Button>}
          {['failed', 'ended', 'none'].includes(status) && state.online && <Button variant="contained" color="inherit" disabled={busy} onClick={() => void again()}>{t('Pay now')}</Button>}
          {status === 'cancelled' && <Button variant="outlined" onClick={onDone}>{t('Buy another one')}</Button>}
        </Stack>
      </Card>
      {!['checking', 'cancelled'].includes(status) && state.payNote && (
        <Card title={t('Another way to pay')}>
          <Typography sx={{ whiteSpace: 'pre-line' }}>{state.payNote}</Typography>
          <Typography variant="body2" color="text.secondary">{t('Please name {{number}}. The code goes out once the shop has the money.', { number })}</Typography>
        </Card>
      )}
    </Stack>
  );
}

export function GiftCardPage() {
  const { api, money, asking } = useStore();
  const [query, setQuery] = useSearchParams();
  const purchase = query.get('pay');
  const state = useApi<GiftOffer>(asking || purchase ? null : `${api}/gift-cards`);
  const [bought, setBought] = useState<Bought | null>(null);
  useTitle(t('Gift cards'), { hidden: !!purchase });
  if (purchase) return <Box sx={{ maxWidth: 640 }}><Paying key={purchase} purchase={purchase} back={query.get('back') === '1'} onDone={() => setQuery({})} /></Box>;
  if (bought) {
    return (
      <Stack spacing={2} sx={{ maxWidth: 640, alignItems: 'flex-start' }}>
        <Title>{t('Thank you')}</Title>
        <Alert severity="success">{t('Your order {{number}} is with the shop.', { number: bought.number })}</Alert>
        <Typography>{t('Please pay {{total}} and name {{number}}. The code goes out by email once the shop has the money.', { total: money(bought.total), number: bought.number })}</Typography>
        <Typography sx={{ whiteSpace: 'pre-line' }}>{bought.payNote}</Typography>
        <Button variant="outlined" onClick={() => setBought(null)}>{t('Buy another one')}</Button>
      </Stack>
    );
  }
  return (
    <Shown state={state}>
      {(offer) => (offer.on ? (
        <Stack spacing={2}>
          <Title>{t('Gift cards')}</Title>
          <Typography>{t('Did you get one?')} <To to="/account/credit">{t('Use its code in your account.')}</To></Typography>
          <Buying offer={offer} onBought={(done, key) => { if (done.online) setQuery({ pay: key }); else setBought(done); }} />
        </Stack>
      ) : <Nothing title={t('Gift cards')} text={t('The shop sells no gift cards at the moment.')} />)}
    </Shown>
  );
}
