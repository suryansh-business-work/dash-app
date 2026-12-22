import type { CustomSections } from '@dashapp/platform-ui';
import { CollectionsPage } from './CollectionsPage.tsx';
import { CouponsPage } from './CouponsPage.tsx';
import { CustomersPage } from './CustomersPage.tsx';
import { Dashboard } from './Dashboard.tsx';
import { LoyaltyPage } from './LoyaltyPage.tsx';
import { OnlinePage } from './online/OnlinePage.tsx';
import { OrdersPage } from './orders/OrdersPage.tsx';
import { ShopPage } from './page/ShopPage.tsx';
import { PagesPage } from './PagesPage.tsx';
import { ProductsPage } from './products/ProductsPage.tsx';
import { CartsPage } from './programs/CartsPage.tsx';
import { CreditPage } from './programs/CreditPage.tsx';
import { GiftCardsPage } from './programs/GiftCardsPage.tsx';
import { PostcodesPage } from './programs/PostcodesPage.tsx';
import { ReferralsPage } from './programs/ReferralsPage.tsx';
import { SubscriptionsPage } from './programs/SubscriptionsPage.tsx';
import { WarehousesPage } from './shipping/WarehousesPage.tsx';
import { ReturnsPage } from './returns/ReturnsPage.tsx';
import { ReviewsPage } from './ReviewsPage.tsx';
import { SettingsPage } from './SettingsPage.tsx';
import { CodPage } from './shipping/CodPage.tsx';
import { ShippingPage } from './shipping/ShippingPage.tsx';
import { StockAlertsPage } from './StockAlertsPage.tsx';
import { StockPage } from './StockPage.tsx';
import { SellerPage } from './vendors/SellerPage.tsx';
import { SellersPage } from './vendors/SellersPage.tsx';
import { TeamPage } from './vendors/TeamPage.tsx';

/** The shop's own pages, by section id of portal.json. Payments, categories, brands, filters, occasions, gift card designs, emails and the rates use the engine's record pages. */
export const custom: CustomSections = {
  overview: Dashboard,
  orders: OrdersPage,
  shipping: ShippingPage,
  cod: CodPage,
  online: OnlinePage,
  returns: ReturnsPage,
  customers: CustomersPage,
  loyalty: LoyaltyPage,
  'store-credit': CreditPage,
  'gift-cards': GiftCardsPage,
  referrals: ReferralsPage,
  subscriptions: SubscriptionsPage,
  carts: CartsPage,
  coupons: CouponsPage,
  warehouses: WarehousesPage,
  postcodes: PostcodesPage,
  'shop-page': ShopPage,
  pages: PagesPage,
  products: ProductsPage,
  stock: StockPage,
  collections: CollectionsPage,
  reviews: ReviewsPage,
  'stock-alerts': StockAlertsPage,
  sellers: SellersPage,
  seller: SellerPage,
  team: TeamPage,
  settings: SettingsPage,
};
