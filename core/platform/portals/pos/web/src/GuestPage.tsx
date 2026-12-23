/**
 * Pages without sign-in (`/s/<token>`): a table's QR page, where guests see the menu, order, call the staff, pay online
 * and rate what they had; and the page an emailed offer links to, answered once with accept or decline.
 */
import {
  ApiError, ColorModeProvider, errorMessage, Form, FormCheckboxes, FormNumber, FormSelect, FormSubmit, FormText, formatMoney, Loading, request, rules, StatusChip,
  useApi, useSchemaForm, useWatch, y, type InferType,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Choice, Menu, MenuItem } from './api.ts';
import { tone } from './food.ts';

/** The token a path opens, or null for the portal itself. */
export const publicToken = (pathname: string): string | null => /^\/s\/([A-Za-z0-9_-]+)\/?$/.exec(pathname)?.[1] ?? null;

type GuestOrder = { id: string; number: string; status: string; total: number; payment: string; rating: number | null; lines: Array<{ name: string; qty: number; note: string }>; pay: { status: string; url: string } | null };
export type TableView = { shop: string; table: { id: string; name: string }; ordering: boolean; payOnline: boolean; menu: Menu | null; calls: Choice[]; asked: string[]; orders: GuestOrder[]; currency: string };
export type OfferView = { shop: string; title: string; kind: string; party: string; amount: number; counterAmount: number | null; terms: string; validUntil: string; status: string; currency: string };
type Answer = { kind: string; org: { name: string }; page: TableView | OfferView };

type CartLine = { item: string; name: string; qty: number; variant: string; modifiers: string[]; note: string; price: number };

export const pickSchema = y.object({
  variant: y.string().default(''),
  modifiers: y.array(y.string().required()).default([]),
  qty: y.number().typeError('Enter a number').integer('Use a whole number').min(1, 'Enter 1 or more').max(20, 'At most 20').required('Enter how many.'),
  note: rules.text(200),
});

export const guestSchema = y.object({
  name: rules.text(80).required('Tell us your name.'),
  phone: y.string().trim().matches(/^(\+?\d[\d ()-]{6,19})?$/, 'Use a phone number like +91 98765 43210.').default(''),
  guests: y.number().typeError('Enter a number').integer('Use a whole number').min(1, 'Enter 1 or more').max(100, 'At most 100').required('Enter how many you are.'),
  note: rules.text(300),
});

export const rateSchema = y.object({
  rating: y.string().required('Choose the stars.'),
  note: rules.text(300),
});

const STARS = [5, 4, 3, 2, 1].map((n) => ({ value: String(n), label: '★'.repeat(n) }));

function closedText(error: Error): string {
  if (!(error instanceof ApiError) || error.status >= 500) return 'This page could not be opened. Please try again in a moment.';
  return (error.body as { status?: string } | null)?.status === 'expired' ? 'This link has expired.' : 'This link is not valid any more.';
}

function Pick({ item, currency, onAdd, onClose }: Readonly<{ item: MenuItem; currency: string; onAdd: (l: CartLine) => void; onClose: () => void }>) {
  const form = useSchemaForm(pickSchema, {
    defaultValues: { variant: item.variants[0]?.name ?? '', modifiers: [], qty: '1', note: '' },
    onSubmit: async (v: InferType<typeof pickSchema>) => {
      const add = (item.variants.find((c) => c.name === v.variant)?.price ?? 0) + item.modifiers.filter((m) => v.modifiers.includes(m.name)).reduce((s, m) => s + m.price, 0);
      onAdd({ item: item.id, name: [item.name, v.variant && `(${v.variant})`, ...v.modifiers.map((m) => `+ ${m}`)].filter(Boolean).join(' '), price: item.price + add, ...v });
      onClose();
    },
  });
  const label = (c: { name: string; price: number }) => `${c.name}${c.price ? ` (+${formatMoney(c.price, currency)})` : ''}`;
  return (
    <Form form={form} label={`Add ${item.name}`}>
      {item.variants.length > 0 && <FormSelect name="variant" label="Size" options={item.variants.map((c) => ({ value: c.name, label: label(c) }))} />}
      {item.modifiers.length > 0 && <FormCheckboxes name="modifiers" label="Extras" options={item.modifiers.map((c) => ({ value: c.name, label: label(c) }))} />}
      <FormNumber name="qty" label="How many" required />
      <FormText name="note" label="Anything the kitchen should know" />
      <Stack direction="row" spacing={1}><FormSubmit>Add to the order</FormSubmit><Button onClick={onClose}>Back</Button></Stack>
    </Form>
  );
}

function Checkout({ cart, send, done }: Readonly<{ cart: CartLine[]; send: (body: object) => Promise<unknown>; done: () => void }>) {
  const form = useSchemaForm(guestSchema, {
    defaultValues: { name: '', phone: '', guests: '2', note: '' },
    onSubmit: async (v: InferType<typeof guestSchema>) => {
      await send({ action: 'order', ...v, lines: cart.map(({ item, qty, variant, modifiers, note }) => ({ item, qty, variant, modifiers, note })) });
      done();
    },
  });
  return (
    <Form form={form} label="Place the order">
      <FormText name="name" label="Your name" required />
      <FormText name="phone" label="WhatsApp number" hint="To hear when your order is ready" />
      <FormNumber name="guests" label="How many are you" required />
      <FormText name="note" label="Note for the kitchen" />
      <Box><FormSubmit>Place the order</FormSubmit></Box>
    </Form>
  );
}

function Rate({ order, send }: Readonly<{ order: string; send: (body: object) => Promise<unknown> }>) {
  const form = useSchemaForm(rateSchema, {
    defaultValues: { rating: '', note: '' },
    onSubmit: async (v: InferType<typeof rateSchema>) => { await send({ action: 'rate', order, rating: Number(v.rating), note: v.note }); },
  });
  const stars = useWatch({ control: form.control, name: 'rating' });
  return (
    <Form form={form} label="Rate your order">
      <FormSelect name="rating" label="How was it" options={STARS} required />
      {stars && <FormText name="note" label="Tell us more" />}
      <Box><FormSubmit>Send</FormSubmit></Box>
    </Form>
  );
}

function Table({ token, view, reload }: Readonly<{ token: string; view: TableView; reload: () => void }>) {
  const [cart, setCart] = useState<CartLine[]>([]);
  const [picking, setPicking] = useState<MenuItem | null>(null);
  const [said, setSaid] = useState('');
  const [problem, setProblem] = useState('');
  const money = (n: number) => formatMoney(n, view.currency);
  const send = async (body: object) => {
    setProblem('');
    try {
      const answer = await request<{ url?: string; number?: string }>(`/api/t/${encodeURIComponent(token)}`, { method: 'POST', body });
      reload();
      return answer;
    } catch (e) {
      setProblem(errorMessage(e));
      throw e;
    }
  };
  const call = async (kind: Choice) => {
    if (await send({ action: 'call', kind: kind.value }).then(() => true, () => false)) setSaid(`${kind.label}: the staff is told.`);
  };
  const pay = async (order: string) => {
    const answer = await send({ action: 'pay', order }).catch(() => null);
    if (answer?.url) window.open(answer.url, '_self');
    else if (answer) setSaid('The payment page is being made. It opens here in a moment.');
  };
  const total = cart.reduce((s, l) => s + l.price * l.qty, 0);
  const menu = view.menu;
  return (
    <Stack spacing={2}>
      <Typography variant="h4" component="h1">{view.shop}</Typography>
      <Typography color="text.secondary">{`Table ${view.table.name}`}</Typography>
      {said && <Alert severity="success" onClose={() => setSaid('')}>{said}</Alert>}
      {problem && <Alert severity="error">{problem}</Alert>}
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
        {view.calls.map((c) => <Button key={c.value} variant="outlined" disabled={view.asked.includes(c.value)} onClick={() => void call(c)}>{view.asked.includes(c.value) ? `${c.label} (asked)` : c.label}</Button>)}
      </Stack>
      {view.orders.map((o) => (
        <Paper key={o.id} variant="outlined" sx={{ p: 2 }}>
          <Stack spacing={1}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}><strong>{o.number}</strong><StatusChip label={o.status} tone={tone(o.status)} /><span>{money(o.total)}</span></Stack>
            {o.lines.map((l, i) => <Typography key={`${l.name}-${i}`} variant="body2">{`${l.qty} × ${l.name}${l.note ? ` (${l.note})` : ''}`}</Typography>)}
            {view.payOnline && o.payment === 'due' && o.status !== 'cancelled' && o.status !== 'placed' && <Box><Button variant="contained" onClick={() => void pay(o.id)}>{o.pay?.url ? 'Pay online again' : 'Pay online'}</Button></Box>}
            {o.payment === 'online' && <Typography color="success.main">Paid online. Thank you!</Typography>}
            {o.rating === null && ['ready', 'served', 'billed'].includes(o.status) && <Rate order={o.id} send={send} />}
            {o.rating !== null && <Typography>{`You rated it ${'★'.repeat(o.rating)}`}</Typography>}
          </Stack>
        </Paper>
      ))}
      {!view.ordering && <Alert severity="info">Please order with the staff.</Alert>}
      {menu && picking && <Pick item={picking} currency={view.currency} onAdd={(l) => setCart([...cart, l])} onClose={() => setPicking(null)} />}
      {menu && !picking && menu.categories.filter((c) => menu.items.some((i) => i.category === c.value)).map((c) => (
        <Stack key={c.value} spacing={1}>
          <Typography variant="h6">{c.label}</Typography>
          {menu.items.filter((i) => i.category === c.value).map((i) => (
            <Stack key={i.id} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Box sx={{ flex: 1 }}><strong>{i.name}</strong>{i.description && <Typography variant="body2" color="text.secondary">{i.description}</Typography>}</Box>
              <span>{money(i.price)}</span>
              <Button onClick={() => setPicking(i)}>Add</Button>
            </Stack>
          ))}
        </Stack>
      ))}
      {cart.length > 0 && (
        <Paper variant="outlined" sx={{ p: 2 }}>
          <Stack spacing={1}>
            <Typography variant="h6">Your order</Typography>
            {cart.map((l, i) => (
              <Stack key={`${l.item}-${i}`} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                <Box sx={{ flex: 1 }}>{`${l.qty} × ${l.name}`}</Box><span>{money(l.price * l.qty)}</span>
                <Button onClick={() => setCart(cart.filter((_, j) => j !== i))}>Remove</Button>
              </Stack>
            ))}
            <strong>{`Total ${money(total)}`}</strong>
            <Checkout cart={cart} send={send} done={() => { setCart([]); setSaid('Your order is sent. The staff will confirm it.'); }} />
          </Stack>
        </Paper>
      )}
    </Stack>
  );
}

function Offer({ token, view, reload }: Readonly<{ token: string; view: OfferView; reload: () => void }>) {
  const [problem, setProblem] = useState('');
  const answer = async (what: 'accept' | 'decline') => {
    try {
      await request(`/api/t/${encodeURIComponent(token)}`, { method: 'POST', body: { answer: what } });
      reload();
    } catch (e) {
      setProblem(errorMessage(e));
    }
  };
  const open = view.status === 'draft' || view.status === 'countered';
  const price = view.counterAmount ?? view.amount;
  return (
    <Stack spacing={2}>
      <Typography variant="h4" component="h1">{view.shop}</Typography>
      <Typography variant="h5">{view.title}</Typography>
      <Typography>{`${view.kind} for ${view.party}: ${formatMoney(price, view.currency)}`}</Typography>
      {view.validUntil && <Typography color="text.secondary">{`Open until ${view.validUntil}`}</Typography>}
      {view.terms && <Typography sx={{ whiteSpace: 'pre-wrap' }}>{view.terms}</Typography>}
      {problem && <Alert severity="error">{problem}</Alert>}
      {open
        ? <Stack direction="row" spacing={1}><Button variant="contained" onClick={() => void answer('accept')}>Accept</Button><Button color="error" onClick={() => void answer('decline')}>Decline</Button></Stack>
        : <Alert severity="info">{`This offer is ${view.status}.`}</Alert>}
    </Stack>
  );
}

function Opened({ token }: Readonly<{ token: string }>) {
  const loaded = useApi<Answer>(`/api/t/${encodeURIComponent(token)}`);
  if (loaded.error) return <Alert severity="info">{closedText(loaded.error)}</Alert>;
  if (!loaded.data) return <Loading />;
  const { kind, page } = loaded.data;
  return kind === 'offer'
    ? <Offer token={token} view={page as OfferView} reload={loaded.reload} />
    : <Table token={token} view={page as TableView} reload={loaded.reload} />;
}

export function GuestPage({ token }: Readonly<{ token: string }>) {
  return (
    <ColorModeProvider>
      <Box sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 6 }, px: 2 }}>
        <Paper variant="outlined" component="main" sx={{ maxWidth: 720, mx: 'auto', p: { xs: 2, sm: 4 } }}><Opened token={token} /></Paper>
      </Box>
    </ColorModeProvider>
  );
}
