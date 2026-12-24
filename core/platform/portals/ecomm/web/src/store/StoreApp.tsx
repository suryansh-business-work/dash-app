/** The shop page: the organization's own shop at `/p/<org>`, open to everybody once it is turned on in the settings. */
import { ApiError, ColorModeProvider, ConfirmProvider, formatMoney, Loading, Problem, t, ThemeToggle, ToastHost, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import { useEffect, useState } from 'react';
import { BrowserRouter, Route, Routes, useLocation, useSearchParams } from 'react-router-dom';
import { AccountPage } from './AccountPage.tsx';
import { shopApi, ShopContext, useStore, type Account, type Facts } from './api.ts';
import { useBag } from './bag.ts';
import { CartDrawer } from './CartDrawer.tsx';
import { CartPage } from './CartPage.tsx';
import { CheckoutPage } from './CheckoutPage.tsx';
import { ContactPage } from './ContactPage.tsx';
import { DealsPage } from './DealsPage.tsx';
import { useKeepCart } from './forms.tsx';
import { Footer, Header } from './Frame.tsx';
import { GiftCardPage } from './GiftCardPage.tsx';
import { HomePage, SavedPage, TextPage } from './HomePage.tsx';
import { ItemPage } from './ItemPage.tsx';
import { InLanguage, LanguageTheme } from './Language.tsx';
import { ListPage } from './ListPage.tsx';
import { Nudge } from './Nudge.tsx';
import { Effect } from './Occasion.tsx';
import { Nothing } from './parts.tsx';
import { SellerShopPage } from './SellerShopPage.tsx';
import { PayPage } from './PayPage.tsx';
import { useStored } from './stored.ts';
import { TrackPage } from './TrackPage.tsx';

/** The organization whose shop an address opens, or null for the portal itself. */
export const shopOf = (pathname: string): string | null => /^\/p\/([a-z0-9-]+)(\/|$)/.exec(pathname)?.[1] ?? null;

/** A new page, and another page of a list, starts at its top. */
function ToTop() {
  const { pathname, search } = useLocation();
  useEffect(() => window.scrollTo(0, 0), [pathname, search]);
  return null;
}

/** Remembers the friend whose link was followed, and keeps the cart of who is signed in, for a reminder and their other devices. */
function Quietly() {
  const { setFriend, account } = useStore();
  const [query] = useSearchParams();
  const code = query.get('ref');
  // The code stays after the address changes; it is kept once.
  useEffect(() => { if (code && /^[a-z0-9]{4,20}$/i.test(code)) setFriend(code.toUpperCase()); }, [code]);
  useKeepCart(account?.email ?? '');
  useBag();
  return null;
}

function Open({ org, api, facts }: Readonly<{ org: string; api: string; facts: Facts }>) {
  const stored = useStored(org);
  const mine = useApi<{ account: Account | null }>(facts.accountsOn ? `${api}/account` : null);
  // What a form answered is newer than what was read when the page opened.
  const [changed, setAccount] = useState<Account | null>();
  const [cartOpen, openCart] = useState(false);
  const shop = {
    ...stored, org, api, facts, setAccount, cartOpen, openCart,
    account: changed === undefined ? mine.data?.account ?? null : changed,
    asking: mine.loading && changed === undefined,
    money: (amount: number) => formatMoney(amount, facts.currency),
    image: (id: string) => `${api}/images/${encodeURIComponent(id)}`,
  };
  return (
    <ShopContext.Provider value={shop}>
      <BrowserRouter basename={`/p/${org}`}>
        <ToTop />
        <Quietly />
        <Effect name={facts.occasion?.effect} />
        <Box sx={{ minHeight: '100vh', display: 'flex', flexDirection: 'column', bgcolor: 'background.default', color: 'text.primary' }}>
          <Header toggle={<ThemeToggle />} />
          <Box component="main" id="main" tabIndex={-1} sx={{ flexGrow: 1, width: '100%', maxWidth: 1240, mx: 'auto', px: 2, py: { xs: 2, md: 3 }, outline: 'none' }}>
            {facts.testOn && <Alert severity="warning" sx={{ mb: 2 }}>{t('This shop is only being tried out. Nothing you order here is sent, and nothing is paid.')}</Alert>}
            {!facts.open && <Alert severity="info" sx={{ mb: 2 }}>{t('The shop takes no orders at the moment. You can still look around.')}</Alert>}
            <Routes>
              <Route path="/" element={<HomePage />} />
              <Route path="/shop" element={<ListPage />} />
              <Route path="/deals" element={<DealsPage />} />
              <Route path="/item/:slug" element={<ItemPage />} />
              <Route path="/cart" element={<CartPage />} />
              <Route path="/checkout" element={<CheckoutPage />} />
              <Route path="/account/:part?" element={<AccountPage />} />
              <Route path="/gift-cards" element={<GiftCardPage />} />
              <Route path="/pay" element={<PayPage />} />
              <Route path="/contact" element={<ContactPage />} />
              <Route path="/track" element={<TrackPage />} />
              <Route path="/saved" element={<SavedPage />} />
              <Route path="/pages/:slug" element={<TextPage />} />
              <Route path="/sellers/:slug" element={<SellerShopPage />} />
              <Route path="*" element={<Nothing title={t('Page not found')} text={t('There is nothing at this address.')} />} />
            </Routes>
          </Box>
          <Footer />
          <Nudge />
          <CartDrawer />
        </Box>
      </BrowserRouter>
    </ShopContext.Provider>
  );
}

function Shop({ org }: Readonly<{ org: string }>) {
  const api = shopApi(org);
  const { data, error, reload } = useApi<Facts>(api);
  if (data) return <InLanguage org={org} api={api} facts={data}><Open org={org} api={api} facts={data} /></InLanguage>;
  const closed = error instanceof ApiError && error.status === 404;
  return (
    <Box component="main" sx={{ minHeight: '100vh', bgcolor: 'background.default', color: 'text.primary', p: 3 }}>
      {!error && <Loading />}
      {closed && <Alert severity="info">{t('This shop is not open.')}</Alert>}
      {error && !closed && <Problem error={error} retry={reload} />}
    </Box>
  );
}

export function StoreApp({ org }: Readonly<{ org: string }>) {
  return <ColorModeProvider><LanguageTheme><ConfirmProvider><Shop org={org} /></ConfirmProvider><ToastHost /></LanguageTheme></ColorModeProvider>;
}
