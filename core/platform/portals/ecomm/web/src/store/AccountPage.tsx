/** The shopper's account: signing in with a code from an email, and their orders, returns, addresses, store credit, friends and details. */
import { Card, Empty, formatDate, formatDateTime, FormDialog, Loading, notifySuccess, StatusChip, useConfirm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import MuiPagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { Link as RouterLink, useLocation, useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { NO_ADDRESS, type SavedAddress } from '../api.ts';
import { act, AddressFields, AddressText, Field, Row, Toggle, type Errors } from '../common.tsx';
import { CREDIT_LABELS, toneOf } from '../labels.ts';
import { post, useStore, type Account, type MyCredit, type MyOrders, type MyReturns } from './api.ts';
import { Filled, useForm, useMine } from './forms.tsx';
import { useTitle } from './head.ts';
import { Nothing, Shown, Title, To } from './parts.tsx';
import { MySubscriptions } from './Subscriptions.tsx';
import { RETURNS, STATUS } from './TrackPage.tsx';

type Mine = { account: Account };

/** An address of this shop to go on to, never one of another website. */
const inside = (next: string): string => (/^\/(?!\/)/.test(next) ? next : '/account');

/** First the email, then the code that was sent to it. */
function SignIn() {
  const { api, contact, facts, friend, setAccount, setFriend } = useStore();
  const [query] = useSearchParams();
  const { pathname } = useLocation();
  const navigate = useNavigate();
  const [email, setEmail] = useState(contact?.email ?? '');
  const [name, setName] = useState(contact?.name ?? '');
  const [ticket, setTicket] = useState('');
  const [code, setCode] = useState('');
  const form = useForm();
  useTitle('Sign in', { hidden: true });
  const ask = async () => setTicket((await post<{ ticket: string }>(`${api}/account/code`, { email })).ticket);
  const verify = async () => {
    const { account } = await post<Mine>(`${api}/account/verify`, { ticket, code, name, referral: friend });
    setAccount(account);
    setFriend('');
    void navigate(inside(query.get('next') ?? pathname), { replace: true });
  };
  return (
    <Stack spacing={2} sx={{ maxWidth: 480 }}>
      <Title text={ticket ? `We sent a code to ${email}. It counts for 10 minutes.` : 'There is no password: we send a code to your email.'}>Sign in</Title>
      {facts.referralsOn && friend && <Alert severity="info">A friend sent you, with the code {friend}.</Alert>}
      <Card>
        <Box component="form" noValidate aria-label="Sign in" onSubmit={(event) => void form.submit(ticket ? verify : ask)(event)}>
          <Stack spacing={1.5}>
            {ticket ? (
              <>
                <Filled label="Code from the email" fill="one-time-code" value={code} onChange={setCode} error={form.errors.code} required />
                <Filled label="Your name" fill="name" value={name} onChange={setName} error={form.errors.name} help="If this is your first time here." />
              </>
            ) : <Filled label="Email" fill="email" type="email" value={email} onChange={setEmail} error={form.errors.email} required />}
            {form.problem}
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
              <Button type="submit" variant="contained" color="inherit" disabled={form.busy}>{ticket ? 'Sign in' : 'Send me a code'}</Button>
              {ticket && <Button onClick={() => { setTicket(''); setCode(''); }}>Use another email or a new code</Button>}
            </Stack>
          </Stack>
        </Box>
      </Card>
      <To to="/track">Look for one order without signing in</To>
    </Stack>
  );
}

/** A page of a list with the ways to the others. */
function Listed<T extends { items: unknown[]; pages: number }>({ path, empty, children }: Readonly<{ path: string; empty: string; children: (data: T) => ReactNode }>) {
  const [page, setPage] = useState(1);
  const state = useMine<T>(`${path}?page=${page}`);
  return (
    <Shown state={state}>
      {(data) => (
        <Stack spacing={1.5}>
          {data.items.length === 0 ? <Empty>{empty}</Empty> : children(data)}
          {data.pages > 1 && <MuiPagination count={data.pages} page={page} onChange={(_, next) => setPage(next)} />}
        </Stack>
      )}
    </Shown>
  );
}

const ROW = { gap: 1.5, alignItems: 'center', flexWrap: 'wrap', py: 1, borderBottom: 1, borderColor: 'divider' } as const;
const LIST = { listStyle: 'none', m: 0, p: 0 };

function Orders() {
  const { money } = useStore();
  return (
    <Listed<MyOrders> path="orders" empty="You ordered nothing yet.">
      {({ items }) => (
        <Box component="ul" aria-label="Your orders" sx={LIST}>
          {items.map((o) => (
            <Stack key={o.number} component="li" direction="row" sx={ROW}>
              <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                <To to={`/track?order=${encodeURIComponent(o.number)}`}>{o.number}</To>
                <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{o.items}</Typography>
                <Typography variant="caption" color="text.secondary">{formatDateTime(o.placedAt)}</Typography>
              </Box>
              <StatusChip label={STATUS[o.status] ?? o.status} tone={toneOf(o.status)} />
              <Typography>{money(o.total)}</Typography>
            </Stack>
          ))}
        </Box>
      )}
    </Listed>
  );
}

function Returns() {
  const { money } = useStore();
  return (
    <Listed<MyReturns> path="returns" empty="You sent nothing back. Open a delivered order to do so.">
      {({ items }) => (
        <Box component="ul" aria-label="Your returns" sx={LIST}>
          {items.map((r) => (
            <Stack key={r.number} component="li" direction="row" sx={ROW}>
              <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                <Typography>{r.number} of <To to={`/track?order=${encodeURIComponent(r.orderNumber)}`}>{r.orderNumber}</To></Typography>
                <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{r.items}</Typography>
                <Typography variant="caption" color="text.secondary">{formatDateTime(r.openedAt)}</Typography>
              </Box>
              <StatusChip label={RETURNS[r.status] ?? r.status} tone={toneOf(r.status)} />
              {!!r.refundAmount && <Typography>{money(r.refundAmount)}</Typography>}
            </Stack>
          ))}
        </Box>
      )}
    </Listed>
  );
}

function AddressDialog({ start, onClose }: Readonly<{ start: SavedAddress | null; onClose: () => void }>) {
  const { api, setAccount } = useStore();
  const [label, setLabel] = useState(start?.label ?? '');
  const [address, setAddress] = useState({ ...NO_ADDRESS, ...start?.address });
  const [main, setMain] = useState(start?.main ?? false);
  const [errors, setErrors] = useState<Errors>({});
  const submit = async () => {
    setAccount((await post<Mine>(`${api}/account/addresses`, { id: start?.id ?? '', label, address, main })).account);
    notifySuccess('The address was saved.');
    onClose();
  };
  const refused = (fields: Errors) => setErrors(Object.fromEntries(Object.entries(fields).map(([key, message]) => [key.replace(/^address\./, ''), message])));
  return (
    <FormDialog title={start ? 'Change the address' : 'New address'} submitLabel="Save the address" onSubmit={submit} onFieldErrors={refused} onClose={onClose}>
      <Field label="What you call it" value={label} onChange={setLabel} error={errors.label} help="Such as Home or Office." />
      <AddressFields group="Address" value={address} onChange={setAddress} errors={errors} />
      {errors.address && <Typography variant="body2" color="error">{errors.address}</Typography>}
      {!start?.main && <Toggle label="Start the checkout with this one" value={main} onChange={setMain} />}
    </FormDialog>
  );
}

function Addresses({ account }: Readonly<{ account: Account }>) {
  const { api, setAccount } = useStore();
  const confirm = useConfirm();
  const [open, setOpen] = useState<SavedAddress | 'new' | null>(null);
  const remove = async (a: SavedAddress) => {
    if (!await confirm({ title: 'Delete this address?', message: 'Orders that are on their way keep it.', confirmLabel: 'Delete', destructive: true })) return;
    await act(async () => setAccount((await post<Mine>(`${api}/account/addresses/delete`, { id: a.id })).account), 'The address was deleted.');
  };
  return (
    <Stack spacing={1.5}>
      {account.addresses.length === 0 && <Empty>No address is saved yet.</Empty>}
      <Box component="ul" aria-label="Your addresses" sx={{ ...LIST, display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(240px, 1fr))' }}>
        {account.addresses.map((a) => {
          const name = a.label || a.address.line1;
          return (
            <li key={a.id}>
              <Card title={a.label || 'Address'}>
                {a.main && <StatusChip label="First choice" tone="info" />}
                <AddressText value={a.address} />
                <Stack direction="row" sx={{ gap: 1, mt: 1 }}>
                  <Button size="small" onClick={() => setOpen(a)} aria-label={`Change ${name}`}>Change</Button>
                  <Button size="small" onClick={() => void remove(a)} aria-label={`Delete ${name}`}>Delete</Button>
                </Stack>
              </Card>
            </li>
          );
        })}
      </Box>
      <Box><Button variant="outlined" onClick={() => setOpen('new')}>Add an address</Button></Box>
      {open && <AddressDialog start={open === 'new' ? null : open} onClose={() => setOpen(null)} />}
    </Stack>
  );
}

function Credit({ account }: Readonly<{ account: Account }>) {
  const { api, money, setAccount } = useStore();
  const [code, setCode] = useState('');
  // Reads the list again once a card was used.
  const [round, setRound] = useState(0);
  const form = useForm();
  const redeem = form.submit(async () => {
    const { amount, credit } = await post<{ amount: number; credit: number }>(`${api}/account/redeem`, { code });
    notifySuccess(`${money(amount)} was added to your store credit.`);
    setAccount({ ...account, credit });
    setCode('');
    setRound((n) => n + 1);
  });
  return (
    <Stack spacing={2}>
      <Typography>You have <strong>{money(account.credit)}</strong> store credit.{account.creditOn && ' Use it at the checkout.'}</Typography>
      <Card title="Use a gift card">
        <Box component="form" noValidate aria-label="Use a gift card" onSubmit={(event) => void redeem(event)}>
          <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
            <Field label="Code of the gift card" value={code} onChange={setCode} error={form.errors.code} />
            <Button type="submit" variant="outlined" disabled={form.busy || !code.trim()}>Use it</Button>
          </Stack>
          {!form.errors.code && form.problem}
        </Box>
      </Card>
      <Listed<MyCredit> key={round} path="credit" empty="Nothing came in or went out yet.">
        {({ items, ends }) => (
          <>
            {ends && <Alert severity="info">{money(ends.amount)} can be used until {formatDate(ends.until)}.</Alert>}
            <Box component="ul" aria-label="Your store credit" sx={LIST}>
              {items.map((e) => (
                <Stack key={e.id} component="li" direction="row" sx={ROW}>
                  <Box sx={{ flexGrow: 1 }}>
                    <Typography>{CREDIT_LABELS[e.kind] ?? e.kind}{e.order && `, ${e.order}`}</Typography>
                    <Typography variant="caption" color="text.secondary">{formatDateTime(e.at)}{e.until && `, until ${formatDate(e.until)}`}</Typography>
                  </Box>
                  <Typography>{money(e.amount)}</Typography>
                </Stack>
              ))}
            </Box>
          </>
        )}
      </Listed>
    </Stack>
  );
}

function Friends({ of }: Readonly<{ of: NonNullable<Account['referral']> }>) {
  const { money } = useStore();
  const copy = (text: string, done: string) => void act(() => navigator.clipboard.writeText(text), done);
  const what = of.reward === null ? 'a coupon' : `${money(of.reward)} store credit`;
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      {of.welcome && <Alert severity="success">A friend sent you. Use the code {of.welcome} on your first order.</Alert>}
      <Typography>Send your code to friends. When one of them signs up and gets a first order{of.minOrder > 0 && ` of at least ${money(of.minOrder)}`}, you get {what}.</Typography>
      <Card title="Your code">
        <Stack spacing={1.5}>
          <Typography sx={{ fontSize: '1.5rem', fontWeight: 650, letterSpacing: 2 }}>{of.code}</Typography>
          <TextField label="What you can send" value={of.message} multiline size="small" fullWidth slotProps={{ input: { readOnly: true } }} />
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button variant="outlined" onClick={() => copy(of.message, 'The message was copied.')}>Copy the message</Button>
            <Button variant="outlined" onClick={() => copy(of.link, 'The link was copied.')}>Copy the link</Button>
            <Link href={`https://wa.me/?text=${encodeURIComponent(of.message)}`} target="_blank" rel="noopener noreferrer" sx={{ alignSelf: 'center' }}>Send with WhatsApp</Link>
          </Stack>
        </Stack>
      </Card>
      <Typography variant="body2">{of.joined} signed up, {of.bought} bought{of.earned > 0 && `, you earned ${money(of.earned)}`}.</Typography>
    </Stack>
  );
}

function Details({ account }: Readonly<{ account: Account }>) {
  const { api, setAccount, emptyBag } = useStore();
  const [me, setMe] = useState({ name: account.name, phone: account.phone ?? '', marketing: account.marketing });
  const form = useForm();
  const save = form.submit(async () => {
    setAccount((await post<Mine>(`${api}/account/profile`, me)).account);
    notifySuccess('Your details were saved.');
  });
  const leave = (everywhere: boolean) => void act(async () => {
    await post(`${api}/account/sign-out`, { everywhere });
    // First nobody is signed in, then the cart empties: otherwise the account's would too.
    flushSync(() => setAccount(null));
    emptyBag();
  }, 'You are signed out.');
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      <Card>
        <Box component="form" noValidate aria-label="Your details" onSubmit={(event) => void save(event)}>
          <Stack spacing={1.5}>
            <Row>
              <Filled label="Name" fill="name" value={me.name} onChange={(name) => setMe((now) => ({ ...now, name }))} error={form.errors.name} required />
              <Filled label="Phone" fill="tel" type="tel" value={me.phone} onChange={(phone) => setMe((now) => ({ ...now, phone }))} error={form.errors.phone} />
            </Row>
            <Typography variant="body2" color="text.secondary">You sign in with {account.email}.</Typography>
            <Toggle label="Send me news and offers" value={me.marketing} onChange={(marketing) => setMe((now) => ({ ...now, marketing }))} />
            {form.problem}
            <Box><Button type="submit" variant="contained" color="inherit" disabled={form.busy}>Save</Button></Box>
          </Stack>
        </Box>
      </Card>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button variant="outlined" onClick={() => leave(false)}>Sign out</Button>
        <Button onClick={() => leave(true)}>Sign out on every device</Button>
      </Stack>
    </Stack>
  );
}

function Mine({ account }: Readonly<{ account: Account }>) {
  const { facts, money } = useStore();
  const part = useParams().part ?? 'orders';
  useTitle('Your account', { hidden: true });
  const parts: Array<[string, string, ReactNode]> = [
    ['orders', 'Orders', <Orders key="orders" />],
    ['returns', 'Returns', <Returns key="returns" />],
    ...(facts.subscriptionsOn ? [['subscriptions', 'Subscriptions', <MySubscriptions key="subscriptions" />] as [string, string, ReactNode]] : []),
    ['addresses', 'Addresses', <Addresses key="addresses" account={account} />],
    ['credit', 'Store credit', <Credit key="credit" account={account} />],
    ...(account.referral ? [['friends', 'Friends', <Friends key="friends" of={account.referral} />] as [string, string, ReactNode]] : []),
    ['details', 'Your details', <Details key="details" account={account} />],
  ];
  const here = parts.find(([id]) => id === part);
  if (!here) return <Nothing title="Page not found" text="There is nothing at this address." />;
  return (
    <Stack spacing={2}>
      <Title text={account.points !== null && account.points > 0 ? `You have ${account.points} points, worth ${money(account.pointsWorth)}. Ask the shop to use them.` : undefined}>Hello {account.name}</Title>
      <Tabs value={part} variant="scrollable" allowScrollButtonsMobile aria-label="Your account" component="nav">
        {parts.map(([id, label]) => <Tab key={id} value={id} label={label} component={RouterLink} to={`/account/${id}`} />)}
      </Tabs>
      <Box>{here[2]}</Box>
    </Stack>
  );
}

export function AccountPage() {
  const { account, asking, facts } = useStore();
  if (!facts.accountsOn) return <Nothing title="No accounts" text="You can order here without signing in." />;
  if (asking) return <Loading />;
  return account ? <Mine account={account} /> : <SignIn />;
}
