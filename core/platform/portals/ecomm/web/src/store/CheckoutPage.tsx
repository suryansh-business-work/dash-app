/** The checkout on one page: who, where to, how it is sent and paid. The server has the last word on every amount. */
import { Card, Loading, msg, Problem, request, t, tn } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormHelperText from '@mui/material/FormHelperText';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { Link as RouterLink, useNavigate } from 'react-router-dom';
import { Choice, Row, Toggle } from '../common.tsx';
import { newKey, NOBODY, payPath, PLACE_PARTS, placeOf, post, useStore, type Account, type Contact, type Place } from './api.ts';
import { Filled, useForm, useKeepCart, useQuote } from './forms.tsx';
import { useTitle } from './head.ts';
import { Nothing, Sums, Title, To, With } from './parts.tsx';
import { PhoneCheck } from './PhoneCheck.tsx';

/** Label, what a browser may fill in, and whether it may stay empty. */
const PLACE: Record<(typeof PLACE_PARTS)[number], [string, string, boolean]> = {
  line1: [msg('Address'), 'address-line1', true], line2: [msg('Address, second line'), 'address-line2', false], city: [msg('City'), 'address-level2', true],
  region: [msg('State or region'), 'address-level1', false], postalCode: [msg('Postal code'), 'postal-code', false], country: [msg('Country'), 'country-name', true],
};

function PlaceFields({ group, at, value, onChange, errors }: Readonly<{ group: string; at: 'delivery' | 'billing'; value: Place; onChange: (value: Place) => void; errors: Record<string, string> }>) {
  return (
    <Box role="group" aria-label={group}>
      <Row>
        {PLACE_PARTS.map((part) => {
          const [label, fill, required] = PLACE[part];
          const kind = at === 'delivery' ? 'shipping' : 'billing';
          return <Filled key={part} label={t(label)} fill={`${kind} ${fill}`} required={required} value={value[part]} onChange={(v) => onChange({ ...value, [part]: v })} error={errors[`${at}.${part}`]} />;
        })}
      </Row>
    </Box>
  );
}

type Way = { value: string; label: string; help?: string | null; disabled?: boolean };
function Ways({ title, name, value, onChange, ways, error, children }: Readonly<{ title: string; name: string; value: string; onChange: (value: string) => void; ways: Way[]; error?: string; children?: ReactNode }>) {
  return (
    <Card title={title}>
      <RadioGroup aria-label={title} name={name} value={value} onChange={(_, next) => onChange(next)}>
        {ways.map((w) => (
          <Box key={w.value}>
            <FormControlLabel value={w.value} control={<Radio size="small" />} label={w.label} disabled={w.disabled} />
            {w.help && <Typography variant="body2" color="text.secondary" sx={{ pl: 4, whiteSpace: 'pre-line' }}>{w.help}</Typography>}
          </Box>
        ))}
      </RadioGroup>
      {error && <FormHelperText error>{error}</FormHelperText>}
      {children}
    </Card>
  );
}

const same = (a: Place, b: Place) => PLACE_PARTS.every((p) => a[p].trim() === b[p].trim());

/** What the form starts with: the account, and what this browser kept from an earlier order. */
function knownAs(account: Account | null, contact: Contact | null): Contact {
  const kept = contact ?? NOBODY;
  if (!account) return kept;
  const main = account.addresses.find((a) => a.main);
  return { name: account.name, email: account.email, phone: account.phone ?? kept.phone, delivery: main ? placeOf(main.address) : kept.delivery };
}

export function CheckoutPage() {
  const { account, asking, cart, facts } = useStore();
  useTitle(t('Checkout'), { hidden: true });
  if (!cart.length) return <Nothing title={t('Your cart is empty')} text={t('Put something in it first.')} />;
  if (asking) return <Loading />;
  if (!account && !facts.guestCheckout) {
    return (
      <Stack spacing={1.5} sx={{ alignItems: 'flex-start' }}>
        <Title text={t('This shop takes orders of people who signed in. It only needs your email.')}>{t('Sign in to order')}</Title>
        <Button component={RouterLink} to="/account?next=/checkout" variant="contained" color="inherit">{t('Sign in')}</Button>
      </Stack>
    );
  }
  return <Form key={account?.email ?? ''} />;
}

function Form() {
  const { api, account, cart, contact, coupon, facts, money, ordered, setAccount, subscription } = useStore();
  const navigate = useNavigate();
  const [who, setWho] = useState(() => knownAs(account, contact));
  const [useCredit, setUseCredit] = useState(false);
  const [saveAddress, setSaveAddress] = useState(false);
  const [billing, setBilling] = useState<Place | null>(null);
  const [rate, setRate] = useState('');
  const [pay, setPay] = useState('open');
  const [note, setNote] = useState('');
  const [website, setWebsite] = useState('');
  /** What the server said about a phone number that should get a code. */
  const [wrongPhone, setWrongPhone] = useState({ phone: '', message: '' });
  // The same key for every try: however often the button is pressed, there is one order.
  const [key] = useState(newKey);
  const { errors, busy, problem, submit } = useForm();
  const asked = { delivery: who.delivery, shippingRate: rate, pay, email: who.email, phone: who.phone, credit: useCredit };
  const { quote, error, fresh, reload } = useQuote(asked);
  // Somebody who is signed in has their cart kept on every page.
  useKeepCart(account ? '' : who.email);
  if (!quote) return error ? <Problem error={error} retry={reload} /> : <Loading />;

  const set = (part: 'name' | 'email' | 'phone') => (value: string) => setWho((now) => ({ ...now, [part]: value }));
  const chosen = quote.shippingRate ?? '';
  const cod = quote.cod;
  const credit = quote.credit ?? 0;
  const covered = quote.due === 0 && !!quote.creditUsed;
  const pays: Way[] = [
    ...(facts.testOn ? [{ value: 'test', label: t('Pay for the test'), help: t('No money moves.') }] : []),
    ...(facts.onlineOn && !facts.testOn ? [{ value: 'online', label: facts.onlinePercent > 0 ? t('Pay online now ({{percent}}% off)', { percent: facts.onlinePercent }) : t('Pay online now'), help: t('You go to the payment page and come back here.') }] : []),
    ...(facts.codOn ? [{
      value: 'delivery', label: cod?.fee ? t('Pay when it arrives ({{fee}} more)', { fee: money(cod.fee) }) : t('Pay when it arrives'), help: cod?.why, disabled: !cod?.ok,
    }] : []),
    ...(facts.payLaterOn ? [{ value: 'later', label: t('Order now, pay by transfer or link'), help: facts.payNote }] : []),
  ];
  const place = submit(async () => {
    try {
      const order = await post<{ number: string; pay: boolean }>(`${api}/orders`, {
        key, lines: cart, coupon, ...(subscription && { subscription }), ...asked, shippingRate: chosen, name: who.name, billing, note, total: quote.total, due: quote.due, saveAddress, website,
      });
      ordered({ number: order.number, key }, who);
      // The order took credit, and may have left an address.
      if (account) request<{ account: Account | null }>(`${api}/account`).then((me) => setAccount(me.account), () => undefined);
      void navigate(order.pay ? payPath(order.number) : `/track?order=${encodeURIComponent(order.number)}&new=1`, { replace: true });
    } catch (failed) {
      reload();
      throw failed;
    }
  });

  return (
    <Box component="form" noValidate onSubmit={(event) => void place(event)}>
      <Stack spacing={2}>
        <Title>{t('Checkout')}</Title>
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', md: 'minmax(0, 1fr) 340px' }, alignItems: 'start' }}>
          <Stack spacing={2}>
            {facts.accountsOn && !account && <Typography><With text={t('Have you been here before? {{it}} and the form fills itself in.')} it={<To to="/account?next=/checkout">{t('Sign in')}</To>} /></Typography>}
            <Card title={t('You')}>
              <Row>
                <Filled label={t('Name')} fill="name" required value={who.name} onChange={set('name')} error={errors.name} />
                <Filled label={t('Email')} fill="email" type="email" required value={who.email} onChange={set('email')} error={errors.email} disabled={!!account} />
                <Filled label={t('Phone')} fill="tel" type="tel" required value={who.phone} onChange={set('phone')} error={errors.phone ?? (wrongPhone.phone === who.phone ? wrongPhone.message : '')} />
              </Row>
              <Box aria-hidden sx={{ position: 'absolute', left: -9999 }}>
                <label>Website<input tabIndex={-1} autoComplete="off" value={website} onChange={(e) => setWebsite(e.target.value)} /></label>
              </Box>
            </Card>
            <Card title={t('Where to')}>
              {!!account?.addresses.length && (
                <Box sx={{ mb: 1.5 }}>
                  <Choice label={t('A saved address')} value={account.addresses.find((a) => same(placeOf(a.address), who.delivery))?.id ?? ''} empty={t('Another address')}
                    options={account.addresses.map((a) => ({ value: a.id, label: [a.label, a.address.line1, a.address.city].filter(Boolean).join(', ') }))}
                    onChange={(id) => setWho((now) => ({ ...now, delivery: id ? placeOf(account.addresses.find((a) => a.id === id)!.address) : NOBODY.delivery }))} />
                </Box>
              )}
              <PlaceFields group={t('Delivery address')} at="delivery" value={who.delivery} onChange={(delivery) => setWho((now) => ({ ...now, delivery }))} errors={errors} />
              {account && !account.addresses.some((a) => same(placeOf(a.address), who.delivery)) && <Toggle label={t('Keep this address in my account')} value={saveAddress} onChange={setSaveAddress} />}
              <Toggle label={t('The bill goes to another address')} value={billing !== null} onChange={(on) => setBilling(on ? NOBODY.delivery : null)} />
              {billing && <PlaceFields group={t('Billing address')} at="billing" value={billing} onChange={setBilling} errors={errors} />}
            </Card>
            {quote.shippingRates.length > 0 && (
              <Ways title={t('How it is sent')} name="shipping" value={chosen} onChange={setRate} error={errors.shippingRate}
                ways={quote.shippingRates.map((r) => ({ value: r.id, label: `${r.name}: ${r.amount > 0 ? money(r.amount) : t('free')}`, help: r.deliveryTime }))} />
            )}
            {credit > 0 && (
              <Card title={t('Store credit')}><Toggle label={t('Use my store credit ({{credit}})', { credit: money(credit) })} value={useCredit} onChange={setUseCredit} help={covered ? t('It pays for everything.') : undefined} /></Card>
            )}
            {!covered && (pays.length > 0
              ? (
                <Ways title={t('How you pay')} name="pay" value={pay} onChange={setPay} ways={pays} error={errors.pay}>
                  {pay === 'delivery' && facts.codCode && !facts.testOn && <PhoneCheck key={who.phone} at={key} phone={who.phone} error={errors.phoneCode} onWrong={(message) => setWrongPhone({ phone: who.phone, message })} />}
                </Ways>
              )
              : <Alert severity="info">{t('Orders cannot be paid here yet. Please contact the shop.')}</Alert>)}
            <Card title={t('Anything the shop should know')}>
              <TextField label={t('Note to the shop')} value={note} onChange={(e) => setNote(e.target.value)} multiline minRows={2} size="small" fullWidth />
            </Card>
          </Stack>
          <Card title={t('Your order')}>
            <Stack spacing={2} aria-busy={!fresh}>
              <Box component="ul" aria-label={t('What you order')} sx={{ listStyle: 'none', m: 0, p: 0 }}>
                {quote.lines.map((l) => <Typography key={l.variant} component="li" variant="body2">{l.quantity} x {l.title ?? t('A product')}{l.problem && `: ${l.problem}`}</Typography>)}
              </Box>
              <To to="/cart">{t('Change the cart')}</To>
              <Sums of={{ ...quote, code: quote.coupon }} />
              {quote.delivers === undefined && <Typography variant="caption" color="text.secondary">{t('Delivery is added once the country is filled in.')}</Typography>}
              {!!quote.deliveryDays && <Typography variant="body2">{tn(quote.deliveryDays, 'It takes about {{count}} day to arrive.', 'It takes about {{count}} days to arrive.')}</Typography>}
              {facts.cartsOn && !account && <Typography variant="caption" color="text.secondary">{t('If you do not finish, the shop may remind you of your cart by email.')}</Typography>}
              {quote.couponProblem && <Alert severity="warning">{quote.couponProblem}</Alert>}
              {quote.problem && <Alert severity="warning">{quote.problem}</Alert>}
              {problem}
              {error && <Problem error={error} retry={reload} />}
              <Button type="submit" variant="contained" color="inherit" disabled={busy || !fresh || !!quote.problem || (pays.length === 0 && !covered)}>{pay === 'online' && !covered ? t('Order and pay') : t('Place the order')}</Button>
            </Stack>
          </Card>
        </Box>
      </Stack>
    </Box>
  );
}
