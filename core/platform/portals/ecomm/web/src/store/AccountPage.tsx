/** The shopper's account: signing in with a code from an email or a password, and their orders, returns, addresses, store credit, friends and details. */
import { Card, Empty, formatDate, formatDateTime, FormDialog, Loading, msg, notifySuccess, StatusChip, t, useConfirm } from '@dashapp/platform-ui';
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
import { Nothing, Shown, Title, To, With } from './parts.tsx';
import { MySubscriptions } from './Subscriptions.tsx';
import { RETURNS, STATUS } from './TrackPage.tsx';

type Mine = { account: Account };

/** An address of this shop to go on to, never one of another website. */
const inside = (next: string): string => (/^\/(?!\/)/.test(next) ? next : '/account');

/** How somebody signs in: with a code alone, with a password, or with a code that also sets a new password. */
type Way = 'code' | 'password' | 'new';
const SAYS: Record<Way, string> = {
  code: msg('We send a code to your email. You need no password.'), password: msg('Use the password you set for this shop.'),
  new: msg('We send a code to your email. With it you choose a new password.'),
};
const PASSWORD_HELP = msg('At least 10 characters. Other devices are signed out.');

/** The email and a password, or first the email and then the code that was sent to it. */
function SignIn() {
  const { api, contact, facts, friend, setAccount, setFriend } = useStore();
  const [query] = useSearchParams();
  const { pathname } = useLocation();
  const navigate = useNavigate();
  const [way, setWay] = useState<Way>('code');
  const [email, setEmail] = useState(contact?.email ?? '');
  const [name, setName] = useState(contact?.name ?? '');
  const [password, setPassword] = useState('');
  const [ticket, setTicket] = useState('');
  const [code, setCode] = useState('');
  const form = useForm();
  useTitle(t('Sign in'), { hidden: true });
  const go = (next: Way) => { setWay(next); setPassword(''); setTicket(''); setCode(''); form.clear(); };
  const enter = ({ account }: Mine) => {
    setAccount(account);
    setFriend('');
    void navigate(inside(query.get('next') ?? pathname), { replace: true });
  };
  const ask = async () => setTicket((await post<{ ticket: string }>(`${api}/account/code`, { email })).ticket);
  const verify = async () => enter(await post<Mine>(`${api}/account/verify`, { ticket, code, name, referral: friend, ...(way === 'new' && { password }) }));
  const known = async () => enter(await post<Mine>(`${api}/account/password`, { email, password }));
  const signs = ticket || way === 'password';
  return (
    <Stack spacing={2} sx={{ maxWidth: 480 }}>
      <Title text={ticket ? t('We sent a code to {{email}}. It counts for 10 minutes.', { email }) : t(SAYS[way])}>{t('Sign in')}</Title>
      {facts.referralsOn && friend && <Alert severity="info">{t('A friend sent you, with the code {{friend}}.', { friend })}</Alert>}
      <Card>
        <Box component="form" noValidate aria-label={t('Sign in')} onSubmit={(event) => void form.submit(way === 'password' ? known : ticket ? verify : ask)(event)}>
          <Stack spacing={1.5}>
            {ticket ? (
              <>
                <Filled label={t('Code from the email')} fill="one-time-code" value={code} onChange={setCode} error={form.errors.code} required />
                {way === 'new' && <Filled label={t('New password')} fill="new-password" type="password" value={password} onChange={setPassword} error={form.errors.password} help={t(PASSWORD_HELP)} required />}
                <Filled label={t('Your name')} fill="name" value={name} onChange={setName} error={form.errors.name} help={t('If this is your first time here.')} />
              </>
            ) : (
              <>
                <Filled label={t('Email')} fill="email" type="email" value={email} onChange={setEmail} error={form.errors.email} required />
                {way === 'password' && <Filled label={t('Password')} fill="current-password" type="password" value={password} onChange={setPassword} error={form.errors.password} required />}
              </>
            )}
            {form.problem}
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
              <Button type="submit" variant="contained" color="inherit" disabled={form.busy}>{signs ? t('Sign in') : t('Send me a code')}</Button>
              {ticket && <Button onClick={() => { setTicket(''); setCode(''); }}>{t('Use another email or a new code')}</Button>}
              {!ticket && way !== 'password' && <Button onClick={() => go('password')}>{t('Use a password')}</Button>}
              {way === 'password' && <><Button onClick={() => go('code')}>{t('Use a code instead')}</Button><Button onClick={() => go('new')}>{t('Set a new password')}</Button></>}
            </Stack>
          </Stack>
        </Box>
      </Card>
      <To to="/track">{t('Look for one order without signing in')}</To>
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
    <Listed<MyOrders> path="orders" empty={t('You ordered nothing yet.')}>
      {({ items }) => (
        <Box component="ul" aria-label={t('Your orders')} sx={LIST}>
          {items.map((o) => (
            <Stack key={o.number} component="li" direction="row" sx={ROW}>
              <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                <To to={`/track?order=${encodeURIComponent(o.number)}`}>{o.number}</To>
                <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{o.items}</Typography>
                <Typography variant="caption" color="text.secondary">{formatDateTime(o.placedAt)}</Typography>
              </Box>
              <StatusChip label={t(STATUS[o.status] ?? o.status)} tone={toneOf(o.status)} />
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
    <Listed<MyReturns> path="returns" empty={t('You sent nothing back. Open a delivered order to do so.')}>
      {({ items }) => (
        <Box component="ul" aria-label={t('Your returns')} sx={LIST}>
          {items.map((r) => (
            <Stack key={r.number} component="li" direction="row" sx={ROW}>
              <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                <Typography><With text={t('{{number}} of {{it}}', { number: r.number })} it={<To to={`/track?order=${encodeURIComponent(r.orderNumber)}`}>{r.orderNumber}</To>} /></Typography>
                <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{r.items}</Typography>
                <Typography variant="caption" color="text.secondary">{formatDateTime(r.openedAt)}</Typography>
              </Box>
              <StatusChip label={t(RETURNS[r.status] ?? r.status)} tone={toneOf(r.status)} />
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
    notifySuccess(t('The address was saved.'));
    onClose();
  };
  const refused = (fields: Errors) => setErrors(Object.fromEntries(Object.entries(fields).map(([key, message]) => [key.replace(/^address\./, ''), message])));
  return (
    <FormDialog title={start ? t('Change the address') : t('New address')} submitLabel={t('Save the address')} onSubmit={submit} onFieldErrors={refused} onClose={onClose}>
      <Field label={t('What you call it')} value={label} onChange={setLabel} error={errors.label} help={t('Such as Home or Office.')} />
      <AddressFields group={t('Address')} value={address} onChange={setAddress} errors={errors} />
      {errors.address && <Typography variant="body2" color="error">{errors.address}</Typography>}
      {!start?.main && <Toggle label={t('Start the checkout with this one')} value={main} onChange={setMain} />}
    </FormDialog>
  );
}

function Addresses({ account }: Readonly<{ account: Account }>) {
  const { api, setAccount } = useStore();
  const confirm = useConfirm();
  const [open, setOpen] = useState<SavedAddress | 'new' | null>(null);
  const remove = async (a: SavedAddress) => {
    if (!await confirm({ title: t('Delete this address?'), message: t('Orders that are on their way keep it.'), confirmLabel: t('Delete'), destructive: true })) return;
    await act(async () => setAccount((await post<Mine>(`${api}/account/addresses/delete`, { id: a.id })).account), t('The address was deleted.'));
  };
  return (
    <Stack spacing={1.5}>
      {account.addresses.length === 0 && <Empty>{t('No address is saved yet.')}</Empty>}
      <Box component="ul" aria-label={t('Your addresses')} sx={{ ...LIST, display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(240px, 1fr))' }}>
        {account.addresses.map((a) => {
          const name = a.label || a.address.line1;
          return (
            <li key={a.id}>
              <Card title={a.label || t('Address')}>
                {a.main && <StatusChip label={t('First choice')} tone="info" />}
                <AddressText value={a.address} />
                <Stack direction="row" sx={{ gap: 1, mt: 1 }}>
                  <Button size="small" onClick={() => setOpen(a)} aria-label={t('Change {{name}}', { name })}>{t('Change')}</Button>
                  <Button size="small" onClick={() => void remove(a)} aria-label={t('Delete {{name}}', { name })}>{t('Delete')}</Button>
                </Stack>
              </Card>
            </li>
          );
        })}
      </Box>
      <Box><Button variant="outlined" onClick={() => setOpen('new')}>{t('Add an address')}</Button></Box>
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
    notifySuccess(t('{{amount}} was added to your store credit.', { amount: money(amount) }));
    setAccount({ ...account, credit });
    setCode('');
    setRound((n) => n + 1);
  });
  return (
    <Stack spacing={2}>
      <Typography><With text={account.creditOn ? t('You have {{it}} store credit. Use it at the checkout.') : t('You have {{it}} store credit.')} it={<strong>{money(account.credit)}</strong>} /></Typography>
      <Card title={t('Use a gift card')}>
        <Box component="form" noValidate aria-label={t('Use a gift card')} onSubmit={(event) => void redeem(event)}>
          <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start' }}>
            <Field label={t('Code of the gift card')} value={code} onChange={setCode} error={form.errors.code} />
            <Button type="submit" variant="outlined" disabled={form.busy || !code.trim()}>{t('Use it')}</Button>
          </Stack>
          {!form.errors.code && form.problem}
        </Box>
      </Card>
      <Listed<MyCredit> key={round} path="credit" empty={t('Nothing came in or went out yet.')}>
        {({ items, ends }) => (
          <>
            {ends && <Alert severity="info">{t('{{amount}} can be used until {{until}}.', { amount: money(ends.amount), until: formatDate(ends.until) })}</Alert>}
            <Box component="ul" aria-label={t('Your store credit')} sx={LIST}>
              {items.map((e) => (
                <Stack key={e.id} component="li" direction="row" sx={ROW}>
                  <Box sx={{ flexGrow: 1 }}>
                    <Typography>{t(CREDIT_LABELS[e.kind] ?? e.kind)}{e.order && `, ${e.order}`}</Typography>
                    <Typography variant="caption" color="text.secondary">{e.until ? t('{{day}}, until {{until}}', { day: formatDateTime(e.at), until: formatDate(e.until) }) : formatDateTime(e.at)}</Typography>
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
  const least = of.minOrder > 0 ? money(of.minOrder) : '';
  const reward = of.reward === null ? '' : money(of.reward);
  const how = () => {
    if (least && reward) return t('Send your code to friends. When one of them signs up and gets a first order of at least {{least}}, you get {{reward}} store credit.', { least, reward });
    if (least) return t('Send your code to friends. When one of them signs up and gets a first order of at least {{least}}, you get a coupon.', { least });
    if (reward) return t('Send your code to friends. When one of them signs up and gets a first order, you get {{reward}} store credit.', { reward });
    return t('Send your code to friends. When one of them signs up and gets a first order, you get a coupon.');
  };
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      {of.welcome && <Alert severity="success">{t('A friend sent you. Use the code {{welcome}} on your first order.', { welcome: of.welcome })}</Alert>}
      <Typography>{how()}</Typography>
      <Card title={t('Your code')}>
        <Stack spacing={1.5}>
          <Typography sx={{ fontSize: '1.5rem', fontWeight: 650, letterSpacing: 2 }}>{of.code}</Typography>
          <TextField label={t('What you can send')} value={of.message} multiline size="small" fullWidth slotProps={{ input: { readOnly: true } }} />
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button variant="outlined" onClick={() => copy(of.message, t('The message was copied.'))}>{t('Copy the message')}</Button>
            <Button variant="outlined" onClick={() => copy(of.link, t('The link was copied.'))}>{t('Copy the link')}</Button>
            <Link href={`https://wa.me/?text=${encodeURIComponent(of.message)}`} target="_blank" rel="noopener noreferrer" sx={{ alignSelf: 'center' }}>{t('Send with WhatsApp')}</Link>
          </Stack>
        </Stack>
      </Card>
      <Typography variant="body2">{of.earned > 0 ? t('{{joined}} signed up, {{bought}} bought, you earned {{earned}}.', { joined: of.joined, bought: of.bought, earned: money(of.earned) }) : t('{{joined}} signed up, {{bought}} bought.', { joined: of.joined, bought: of.bought })}</Typography>
    </Stack>
  );
}

/** Setting or changing the password takes a code, as signing in without one does. */
function Password({ account }: Readonly<{ account: Account }>) {
  const { api, setAccount } = useStore();
  const [ticket, setTicket] = useState('');
  const [code, setCode] = useState('');
  const [password, setPassword] = useState('');
  const form = useForm();
  const ask = async () => setTicket((await post<{ ticket: string }>(`${api}/account/code`, { email: account.email })).ticket);
  const save = async () => {
    setAccount((await post<Mine>(`${api}/account/verify`, { ticket, code, password })).account);
    setTicket('');
    setCode('');
    setPassword('');
    notifySuccess(t('Your password was set. Other devices are signed out.'));
  };
  const says = account.password ? t('You can sign in with your password or with a code from an email.') : t('You sign in with a code from an email. You can set a password too.');
  return (
    <Card title={t('Password')}>
      <Box component="form" noValidate aria-label={t('Password')} onSubmit={(event) => void form.submit(ticket ? save : ask)(event)}>
        <Stack spacing={1.5}>
          <Typography variant="body2" color="text.secondary">{ticket ? t('We sent a code to {{email}}. It counts for 10 minutes.', { email: account.email }) : says}</Typography>
          {ticket && (
            <Row>
              <Filled label={t('Code from the email')} fill="one-time-code" value={code} onChange={setCode} error={form.errors.code} required />
              <Filled label={t('New password')} fill="new-password" type="password" value={password} onChange={setPassword} error={form.errors.password} help={t(PASSWORD_HELP)} required />
            </Row>
          )}
          {form.problem}
          <Box><Button type="submit" variant="outlined" color="inherit" disabled={form.busy}>{ticket ? t('Save the password') : account.password ? t('Change the password') : t('Set a password')}</Button></Box>
        </Stack>
      </Box>
    </Card>
  );
}

function Details({ account }: Readonly<{ account: Account }>) {
  const { api, setAccount, emptyBag } = useStore();
  const [me, setMe] = useState({ name: account.name, phone: account.phone ?? '', marketing: account.marketing });
  const form = useForm();
  const save = form.submit(async () => {
    setAccount((await post<Mine>(`${api}/account/profile`, me)).account);
    notifySuccess(t('Your details were saved.'));
  });
  const leave = (everywhere: boolean) => void act(async () => {
    await post(`${api}/account/sign-out`, { everywhere });
    // First nobody is signed in, then the cart empties: otherwise the account's would too.
    flushSync(() => setAccount(null));
    emptyBag();
  }, t('You are signed out.'));
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      <Card>
        <Box component="form" noValidate aria-label={t('Your details')} onSubmit={(event) => void save(event)}>
          <Stack spacing={1.5}>
            <Row>
              <Filled label={t('Name')} fill="name" value={me.name} onChange={(name) => setMe((now) => ({ ...now, name }))} error={form.errors.name} required />
              <Filled label={t('Phone')} fill="tel" type="tel" value={me.phone} onChange={(phone) => setMe((now) => ({ ...now, phone }))} error={form.errors.phone} />
            </Row>
            <Typography variant="body2" color="text.secondary">{t('You sign in with {{email}}.', { email: account.email })}</Typography>
            <Toggle label={t('Send me news and offers')} value={me.marketing} onChange={(marketing) => setMe((now) => ({ ...now, marketing }))} />
            {form.problem}
            <Box><Button type="submit" variant="contained" color="inherit" disabled={form.busy}>{t('Save')}</Button></Box>
          </Stack>
        </Box>
      </Card>
      <Password account={account} />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button variant="outlined" onClick={() => leave(false)}>{t('Sign out')}</Button>
        <Button onClick={() => leave(true)}>{t('Sign out on every device')}</Button>
      </Stack>
    </Stack>
  );
}

function Mine({ account }: Readonly<{ account: Account }>) {
  const { facts, money } = useStore();
  const part = useParams().part ?? 'orders';
  useTitle(t('Your account'), { hidden: true });
  const parts: Array<[string, string, ReactNode]> = [
    ['orders', t('Orders'), <Orders key="orders" />],
    ['returns', t('Returns'), <Returns key="returns" />],
    ...(facts.subscriptionsOn ? [['subscriptions', t('Subscriptions'), <MySubscriptions key="subscriptions" />] as [string, string, ReactNode]] : []),
    ['addresses', t('Addresses'), <Addresses key="addresses" account={account} />],
    ['credit', t('Store credit'), <Credit key="credit" account={account} />],
    ...(account.referral ? [['friends', t('Friends'), <Friends key="friends" of={account.referral} />] as [string, string, ReactNode]] : []),
    ['details', t('Your details'), <Details key="details" account={account} />],
  ];
  const here = parts.find(([id]) => id === part);
  if (!here) return <Nothing title={t('Page not found')} text={t('There is nothing at this address.')} />;
  return (
    <Stack spacing={2}>
      <Title text={account.points !== null && account.points > 0 ? t('You have {{points}} points, worth {{worth}}. Ask the shop to use them.', { points: account.points, worth: money(account.pointsWorth) }) : undefined}>{t('Hello {{name}}', { name: account.name })}</Title>
      <Tabs value={part} variant="scrollable" allowScrollButtonsMobile aria-label={t('Your account')} component="nav">
        {parts.map(([id, label]) => <Tab key={id} value={id} label={label} component={RouterLink} to={`/account/${id}`} />)}
      </Tabs>
      <Box>{here[2]}</Box>
    </Stack>
  );
}

export function AccountPage() {
  const { account, asking, facts } = useStore();
  if (!facts.accountsOn) return <Nothing title={t('No accounts')} text={t('You can order here without signing in.')} />;
  if (asking) return <Loading />;
  return account ? <Mine account={account} /> : <SignIn />;
}
