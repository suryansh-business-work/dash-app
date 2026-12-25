/** What stands around every page of the shop: the name, search, the ways in and the cart above; how to reach the shop below. */
import { msg, t, useApi, useDebounced } from '@dashapp/platform-ui';
import AccountCircleOutlined from '@mui/icons-material/AccountCircleOutlined';
import FavoriteBorder from '@mui/icons-material/FavoriteBorder';
import LocalShippingOutlined from '@mui/icons-material/LocalShippingOutlined';
import Menu from '@mui/icons-material/Menu';
import ShoppingCartOutlined from '@mui/icons-material/ShoppingCartOutlined';
import Alert from '@mui/material/Alert';
import Autocomplete from '@mui/material/Autocomplete';
import Badge from '@mui/material/Badge';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Drawer from '@mui/material/Drawer';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type MouseEvent, type ReactNode } from 'react';
import { Link as RouterLink, useLocation, useNavigate } from 'react-router-dom';
import { listOf, post, useStore, type Suggestions } from './api.ts';
import { Filled, Trap, useForm } from './forms.tsx';
import { InstallApp } from './InstallApp.tsx';
import { LanguagePicker } from './Language.tsx';
import { MegaMenu } from './MegaMenu.tsx';
import { onColour } from './Occasion.tsx';
import { leading, To } from './parts.tsx';

type Hit = { key: string; label: string; kind: string; to: string };
const KINDS = { category: msg('Category'), brand: msg('Brand') } as const;

/** Finds products, categories and brands while somebody types; Enter searches for the words. */
function Search() {
  const { api, money } = useStore();
  const navigate = useNavigate();
  const [typed, setTyped] = useState('');
  const q = useDebounced(typed.trim(), 250);
  const { data } = useApi<Suggestions>(q.length > 1 ? `${api}/suggest?${new URLSearchParams({ q }).toString()}` : null);
  const hits: Hit[] = q.length > 1 && data ? [
    ...data.groups.map((g) => ({ key: `${g.kind}-${g.slug}`, label: g.name, kind: t(KINDS[g.kind]), to: listOf(g.kind, g.slug) })),
    ...data.products.map((p) => ({ key: p.id, label: p.name, kind: money(p.price), to: `/item/${p.slug}` })),
  ] : [];
  return (
    <Autocomplete<Hit, false, true, true>
      freeSolo disableClearable options={hits} filterOptions={(all) => all} getOptionKey={(o) => (o as Hit).key} getOptionLabel={(o) => (typeof o === 'string' ? o : o.label)}
      inputValue={typed} onInputChange={(_, next) => setTyped(next)} value=""
      onChange={(_, hit) => void navigate(typeof hit === 'string' ? listOf('q', hit.trim()) : hit.to)}
      renderOption={({ key, ...props }, o) => (
        <li key={key} {...props}>
          <Typography variant="body2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{o.label}</Typography>
          <Typography variant="caption" color="text.secondary" sx={{ pl: 1 }}>{o.kind}</Typography>
        </li>
      )}
      renderInput={(params) => <TextField {...params} label={t('Search the shop')} size="small" />}
    />
  );
}

/** Categories under `parent`, and theirs. */
function Tree({ parent, onGo }: Readonly<{ parent: string | null; onGo: () => void }>) {
  const { categories } = useStore().facts;
  // One whose parent is not shown stands at the top.
  const above = (id: string | null) => (categories.some((c) => c.id === id) ? id : null);
  const here = categories.filter((c) => above(c.parent) === parent);
  if (!here.length) return null;
  return (
    <Box component="ul" sx={{ listStyle: 'none', m: 0, p: 0, pl: parent ? 2 : 0 }}>
      {here.map((c) => (
        <li key={c.id}>
          <Button component={RouterLink} to={listOf('category', c.slug)} onClick={onGo} sx={{ justifyContent: 'flex-start' }} fullWidth>{c.name}</Button>
          <Tree parent={c.id} onGo={onGo} />
        </li>
      ))}
    </Box>
  );
}

function Browse({ onClose }: Readonly<{ onClose: () => void }>) {
  const { facts } = useStore();
  const lists = ([[t('Collections'), 'collection', facts.collections], [t('Brands'), 'brand', facts.brands]] as const).filter(([, , all]) => all.length > 0);
  return (
    <Drawer open onClose={onClose} slotProps={{ paper: { 'aria-label': t('Browse the shop'), sx: { width: 300, maxWidth: '90vw', p: 2 } } }}>
      <Stack component="nav" aria-label={t('Everything in the shop')} spacing={1.5}>
        <Button component={RouterLink} to="/shop" onClick={onClose} variant="outlined">{t('All products')}</Button>
        {facts.dealsOn && <Button component={RouterLink} to="/deals" onClick={onClose} sx={{ justifyContent: 'flex-start' }}>{t('Deals')}</Button>}
        {facts.giftCardsOn && <Button component={RouterLink} to="/gift-cards" onClick={onClose} sx={{ justifyContent: 'flex-start' }}>{t('Gift cards')}</Button>}
        {facts.links.header.map((l) => <Button key={`${l.label} ${l.link}`} {...leading(l.link)} onClick={onClose} sx={{ justifyContent: 'flex-start' }}>{l.label}</Button>)}
        <Tree parent={null} onGo={onClose} />
        {lists.map(([title, key, all]) => (
          <Box key={key}>
            <Typography variant="h3" component="h2">{title}</Typography>
            {all.map((g) => <Button key={g.slug} component={RouterLink} to={listOf(key, g.slug)} onClick={onClose} sx={{ justifyContent: 'flex-start' }} fullWidth>{g.name}</Button>)}
          </Box>
        ))}
        <Button onClick={onClose} color="inherit">{t('Close')}</Button>
      </Stack>
    </Drawer>
  );
}

export function Header({ toggle }: Readonly<{ toggle: ReactNode }>) {
  const { facts, pieces, saved, account, image, openCart } = useStore();
  const [browsing, setBrowsing] = useState(false);
  const paying = ['/cart', '/checkout'].includes(useLocation().pathname);
  // The cart opens at the side; in a new tab, and where it is shown already, the link is a link.
  const peek = (event: MouseEvent) => {
    if (paying || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    openCart(true);
  };
  const { occasion } = facts;
  const announcement = occasion?.announcement || facts.announcement;
  const logo = occasion?.logo ? image(occasion.logo) : facts.logo;
  const icons = [
    ...(facts.accountsOn ? [{ to: '/account', label: account ? t('Your account: {{name}}', { name: account.name }) : t('Sign in'), icon: <AccountCircleOutlined /> }] : []),
    { to: '/track', label: t('Track an order'), icon: <LocalShippingOutlined /> },
    { to: '/saved', label: t('Saved products ({{count}})', { count: saved.length }), icon: <Badge badgeContent={saved.length} color="primary"><FavoriteBorder /></Badge> },
    { to: '/cart', label: t('Cart ({{pieces}})', { pieces }), onClick: peek, icon: <Badge badgeContent={pieces} color="primary"><ShoppingCartOutlined /></Badge> },
  ];
  return (
    <Box component="header" sx={{ bgcolor: 'background.paper', borderBottom: 1, borderColor: 'divider' }}>
      <Link href="#main" sx={{ position: 'absolute', left: -9999, '&:focus': { left: 8, top: 8, zIndex: 10, p: 1, bgcolor: 'background.paper' } }}>{t('Skip to the content')}</Link>
      {announcement && <Typography variant="body2" sx={{ textAlign: 'center', px: 2, py: 0.75, bgcolor: 'action.hover', ...onColour(occasion?.colour) }}>{announcement}</Typography>}
      <Stack direction="row" sx={{ maxWidth: 1240, mx: 'auto', px: 2, py: 1, gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <IconButton aria-label={t('Browse')} onClick={() => setBrowsing(true)}><Menu /></IconButton>
        <Link component={RouterLink} to="/" color="inherit" underline="none" sx={{ display: 'flex', alignItems: 'center', gap: 1, minWidth: 0, mr: 'auto' }}>
          {logo && <Box component="img" src={logo} alt="" sx={{ height: 36, maxWidth: 140, objectFit: 'contain' }} />}
          <Typography component="span" variant="subtitle1" sx={{ fontWeight: 650, overflowWrap: 'anywhere' }}>{facts.name}</Typography>
        </Link>
        <Box role="search" sx={{ flex: '1 1 260px', order: { xs: 9, md: 0 }, minWidth: 0 }}><Search /></Box>
        {icons.map((i) => <IconButton key={i.to} component={RouterLink} to={i.to} onClick={'onClick' in i ? i.onClick : undefined} aria-label={i.label}>{i.icon}</IconButton>)}
        <LanguagePicker />
        {toggle}
      </Stack>
      <MegaMenu />
      {browsing && <Browse onClose={() => setBrowsing(false)} />}
    </Box>
  );
}

const hostOf = (url: string) => url.replace(/^https:\/\/(www\.)?/, '').replace(/\/.*$/, '');

/** Signing up for the newsletter; who signed up is asked only once. */
function Newsletter() {
  const { api } = useStore();
  const [email, setEmail] = useState('');
  const [website, setWebsite] = useState('');
  const [done, setDone] = useState(false);
  const form = useForm();
  return (
    <Stack spacing={1} component="form" noValidate aria-label={t('Newsletter')} onSubmit={(event) => void form.submit(async () => { await post(`${api}/newsletter`, { email, website }); setDone(true); })(event)}>
      <Typography variant="h3" component="h2">{t('Newsletter')}</Typography>
      {done ? <Alert severity="success">{t('You are signed up.')}</Alert> : (
        <>
          <Filled label={t('Our news by email')} fill="email" type="email" value={email} onChange={setEmail} error={form.errors.email} />
          <Trap value={website} onChange={setWebsite} />
          {!form.errors.email && form.problem}
          <Box><Button type="submit" size="small" variant="outlined" color="inherit" disabled={form.busy}>{t('Sign up')}</Button></Box>
        </>
      )}
    </Stack>
  );
}

export function Footer() {
  const { facts } = useStore();
  const pages = facts.pages.filter((p) => p.footer);
  return (
    <Box component="footer" sx={{ borderTop: 1, borderColor: 'divider', bgcolor: 'background.paper' }}>
      <Box sx={{ maxWidth: 1240, mx: 'auto', px: 2, py: 3, display: 'grid', gap: 3, gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: 'repeat(auto-fit, minmax(200px, 1fr))' } }}>
        <Stack spacing={0.5}>
          <Typography variant="h3" component="h2">{facts.name}</Typography>
          {facts.address && <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{facts.address}</Typography>}
          {facts.legalName && <Typography variant="caption" color="text.secondary">{facts.legalName}</Typography>}
          {facts.taxNumber && <Typography variant="caption" color="text.secondary">{t('Tax number {{taxNumber}}', { taxNumber: facts.taxNumber })}</Typography>}
          <InstallApp />
        </Stack>
        <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>
          <Typography variant="h3" component="h2">{t('Help')}</Typography>
          <To to="/track">{t('Where is my order?')}</To>
          <To to="/contact">{t('Contact us')}</To>
          {facts.dealsOn && <To to="/deals">{t('Deals')}</To>}
          {facts.giftCardsOn && <To to="/gift-cards">{t('Gift cards')}</To>}
          {facts.email && <Link href={`mailto:${facts.email}`}>{facts.email}</Link>}
          {facts.phone && <Link href={`tel:${facts.phone.replace(/[^\d+]/g, '')}`}>{facts.phone}</Link>}
          {facts.whatsapp && <Link href={`https://wa.me/${facts.whatsapp.replace(/\D/g, '')}`} target="_blank" rel="noopener noreferrer">{t('WhatsApp')}</Link>}
        </Stack>
        {pages.length + facts.socialLinks.length > 0 && (
          <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>
            <Typography variant="h3" component="h2">{t('More')}</Typography>
            {pages.map((p) => <To key={p.slug} to={`/pages/${encodeURIComponent(p.slug)}`}>{p.title}</To>)}
            {facts.socialLinks.map((url) => <Link key={url} href={url} target="_blank" rel="noopener noreferrer">{hostOf(url)}</Link>)}
          </Stack>
        )}
        {facts.links.footer.map((c) => (
          <Stack key={c.title} spacing={0.5} sx={{ alignItems: 'flex-start' }}>
            <Typography variant="h3" component="h2">{c.title}</Typography>
            {c.links.map((l) => <Link key={`${l.label} ${l.link}`} {...leading(l.link)}>{l.label}</Link>)}
          </Stack>
        ))}
        <Newsletter />
      </Box>
    </Box>
  );
}
