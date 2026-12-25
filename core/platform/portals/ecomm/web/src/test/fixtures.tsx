/** Test data shared by the shop's page tests: sessions, API paths, sample answers and small helpers for forms. */
import type { PortalDefinition, PortalRecord } from '@dashapp/platform-ui';
import { record, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, within } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import type { ReactElement } from 'react';
import portal from '../../../portal.json';
import type { Customer, Dashboard, Level, Order, OrderLine, Parcel, Product, Quote, Return, Settings, Try, Variant } from '../api.ts';

// Whole forms are filled in here, and a busy machine (CI, many workspaces at once) needs longer than five seconds for one.
vi.setConfig({ testTimeout: 30_000 });

export const definition = portal as unknown as PortalDefinition;
export const API = '/api/o/acme';
export const SHOP = `${API}/shop`;
export const M = (module: string) => `${API}/m/${module}`;
export const page = <T,>(items: T[], total = items.length) => ({ items, total, page: 1, pageSize: 25 });

function Where() {
  const { pathname, search } = useLocation();
  return <output aria-label="address">{pathname}{search}</output>;
}
/** Renders a page of the shop as an admin (or a member), with the address beside it. */
export const open = (ui: ReactElement, path: string, role: 'admin' | 'member' = 'admin') =>
  renderPage(<>{ui}<Where /></>, { definition, session: sessionAs('ecomm', role), path });
export const address = () => screen.getByRole('status', { name: 'address' }).textContent;

export const type = (label: string | RegExp, value: string, inside: HTMLElement = document.body) => fireEvent.change(within(inside).getByLabelText(label), { target: { value } });
export const click = (name: string | RegExp, inside: HTMLElement = document.body) => fireEvent.click(within(inside).getByRole('button', { name }));
/** Picks an option of a drop-down. */
export async function choose(label: string | RegExp, option: string | RegExp, inside: HTMLElement = document.body) {
  fireEvent.mouseDown(within(inside).getByRole('combobox', { name: label }));
  fireEvent.click(await screen.findByRole('option', { name: option }));
}
/** Types in a picker that loads its options. */
export function search(label: string | RegExp, typed: string, inside: HTMLElement = document.body) {
  const input = within(inside).getByRole('combobox', { name: label });
  act(() => input.focus());
  fireEvent.change(input, { target: { value: typed } });
  return input;
}
/** Searches and picks. */
export async function pick(label: string | RegExp, typed: string, option: string | RegExp, inside: HTMLElement = document.body) {
  search(label, typed, inside);
  fireEvent.click(await screen.findByRole('option', { name: option }));
}
export const dialog = () => screen.findByRole('dialog');

export const level = (change: Partial<Level> = {}): Level => ({
  product: 'p1', name: 'Cotton shirt', status: 'active', variant: 'v1', label: 'M', sku: 'SKU-1', barcode: '890', price: 100, stock: 4, lowStockAt: 5, state: 'low-stock', backorder: false, image: 'f1', batch: '', expiresOn: null, expired: false, ...change,
});
export const jar = level({ product: 'p2', name: 'Glass jar', variant: 'v2', label: '', sku: 'SKU-2', price: 50.5, stock: 0, state: 'not-tracked', image: null });

export const line = (change: Partial<OrderLine> = {}): OrderLine => ({
  product: 'p1', variant: 'v1', name: 'Cotton shirt', options: 'M', title: 'Cotton shirt (M)', sku: 'SKU-1', image: 'f1', quantity: 2, price: 100, taxName: 'GST 5', taxCode: '6105',
  taxRate: 5, gross: 200, off: 10, tax: 9.05, total: 190, returnable: true, ...change,
});
const NO_ACTIONS: Order['actions'] = { change: false, contact: false, pack: false, ship: false, deliver: false, track: false, cancel: false, pay: false, refund: false, return: false, lateReturn: false };
export const home = { name: 'Asha Rao', phone: '', line1: '1 Park Street', line2: '', city: 'Pune', region: 'MH', postalCode: '411001', country: 'India' };

export const parcel = ({ can, ...change }: Partial<Omit<Parcel, 'can'>> & { can?: Partial<Parcel['can']> } = {}): Parcel => ({
  on: true, n: 1, number: 'ORD-1001', warehouse: '', lines: [{ title: 'Cotton shirt (M)', sku: 'SKU-1', quantity: 2 }], status: '', text: '', courier: '', awb: '', trackingUrl: '', labelUrl: '', pickupAt: '', eta: '', price: null, currency: '', steps: [], error: '', waiting: null,
  size: { weight: 800, length: 20, width: 15, height: 10 }, collect: 0, prices: null, cancelling: false, can: { rates: false, book: false, label: false, track: false, cancel: false, answer: false, ...can }, ...change,
});
type OrderChange = Partial<Omit<Order, 'record' | 'actions'>> & { values?: PortalRecord['values']; actions?: Partial<Order['actions']>; version?: number };
export const order = ({ values, actions, version = 3, ...change }: OrderChange = {}): Order => ({
  record: record({
    number: 'ORD-1001', status: 'pending', paymentStatus: 'unpaid', customerName: 'Asha Rao', customer: 'c1', email: 'asha@acme.com', phone: '98765', channel: 'phone', payOnDelivery: false,
    units: 2, total: 190, paid: 0, refunded: 0, due: 190, ...values,
  }, { id: 'o1', version, refs: { customer: { id: 'c1', title: 'Asha Rao', deleted: false } } }),
  lines: [line()], delivery: home, billing: null, discountKind: 'amount', discountValue: 10, shippingRate: null, coupon: null, fromShopPage: false, fee: 0, shippingName: '', shippingTax: 0, pricesIncludeTax: true,
  taxes: [{ name: 'GST 5', rate: 5, taxable: 180.95, tax: 9.05 }], pointsUsed: 0, pointsWorth: 0, onlineOff: 0, pointsEarned: 0, subtotal: 200, discount: 10, shipping: 0, tax: 9.05,
  roundOff: { minus: false, amount: 0 }, total: 190, creditUsed: 0, credit: 0, creditOn: true, test: false, subscription: null, events: [{ at: '2026-12-01T10:00:00Z', kind: 'placed', text: 'Order placed', note: '', by: 'asha@acme.com' }],
  actions: { ...NO_ACTIONS, ...actions }, refundable: 0, refundableMoney: change.refundable ?? 0, online: [], toOriginal: 0, refunding: 0, waitsUntil: null, payments: [], returns: [],
  shop: { shopName: 'Acme Shop', legalName: '', taxNumber: '', address: '', email: '', phone: '', website: '', invoiceNote: '' }, parcel: parcel({ on: false }), otherParcels: [], ...change,
});
export const quote = (change: Partial<Quote> = {}): Quote => ({
  ...order(), due: 190, lines: [{ ...line(), left: 4, short: false }], shippingRates: [{ id: 's1', name: 'Courier', amount: 40, deliveryTime: '3 days' }, { id: 's2', name: 'Pick up', amount: 0, deliveryTime: null }], pointsEarned: 2, ...change,
});

export const payment = (values: PortalRecord['values'] = {}) => record({ kind: 'payment', method: 'cash', amount: 190, reference: '', ...values }, { id: `pay-${String(values.kind ?? 'payment')}` });

export const tried = (change: Partial<Try> = {}): Try => ({
  id: 't1', kind: 'payment', order: 'o1', orderNumber: 'ORD-1001', name: 'Asha Rao', email: 'asha@acme.com', amount: 190, currency: 'INR', status: 'paid', provider: 'stripe', payment: 'pay_1', refund: null,
  method: 'card', error: '', back: 0, return: null, events: [{ at: '2026-12-01T10:00:00Z', kind: 'open', text: 'The shopper got the page', note: '', by: '' }],
  createdAt: '2026-12-01T10:00:00Z', updatedAt: '2026-12-01T10:05:00Z', endsAt: '2026-12-01T11:00:00Z', canAsk: false, canRetry: false, ...change,
});

type ReturnChange = { values?: PortalRecord['values']; actions?: Partial<Return['actions']>; version?: number } & Partial<Omit<Return, 'record' | 'actions'>>;
export const returned = ({ values, actions, version = 2, ...change }: ReturnChange = {}): Return => ({
  record: record({ number: 'RET-1001', status: 'requested', order: 'o1', orderNumber: 'ORD-1001', customerName: 'Asha Rao', email: 'asha@acme.com', reason: 'damaged', units: 2, refundAmount: 190, comments: 'A hole', items: '2 x Cotton shirt', ...values }, { id: 'r1', version }),
  lines: [{ product: 'p1', variant: 'v1', title: 'Cotton shirt (M)', sku: 'SKU-1', image: 'f1', quantity: 2, amount: 190, restocked: 0 }],
  events: [], worth: 190, toCredit: false, toOriginal: false, parcel: { ...parcel({ on: false, number: 'RET-1001' }), from: null, warehouse: null }, actions: { approve: false, reject: false, receive: false, refund: false, close: false, ...actions }, ...change,
});

export const buyer = record({
  name: 'Asha Rao', email: 'asha@acme.com', phone: '9876543210', line1: '1 Park Street', city: 'Pune', region: 'MH', postalCode: '411001', country: 'India', tags: ['vip'], orders: 1, spent: 190, points: 120, marketing: true,
}, { id: 'c1', version: 5 });
export const customer = (change: Partial<Customer> = {}): Customer => ({ record: buyer, orders: [], returns: [], reviews: [], points: [], pointsWorth: 12, loyaltyOn: true, credit: 0, creditLog: [], addresses: [], ...change });

export const variant = (change: Partial<Variant> = {}): Variant => ({
  id: 'v1', sku: 'SKU-1', barcode: '890', options: ['M'], label: 'M', price: 100, compareAtPrice: 120, cost: 60, weight: 200, length: null, width: null, height: null, image: 'f1', active: true, stock: 4,
  batch: '', madeOn: null, expiresOn: null, expired: false, least: null, most: null, ...change,
});
type ProductChange = Partial<Omit<Product, 'record'>> & { values?: PortalRecord['values'] };
export const product = ({ values, ...change }: ProductChange = {}): Product => ({
  record: record({
    name: 'Cotton shirt', slug: 'cotton-shirt', sku: 'SKU-1', status: 'active', stockStatus: 'low-stock', productType: null, category: 'cat1', tags: ['summer'], price: 100, stock: 4, trackStock: true,
    allowBackorder: false, returnable: true, images: [{ id: 'f1', name: 'front.png', mime: 'image/png', size: 10 }], sold: 7, rating: 4.5, reviewCount: 2, shortDescription: 'Soft and light', ...values,
  }, { id: 'p1', version: 6, refs: { category: { id: 'cat1', title: 'Shirts', deleted: false } } }),
  options: [{ name: 'Size', values: ['M'] }], variants: [variant()],
  content: { highlights: ['Soft'], specifications: [{ name: 'Material', value: 'Cotton' }], questions: [{ name: 'Does it shrink?', value: 'No' }], howToUse: 'Wear it', care: 'Wash cold' },
  facets: [], subscribe: { on: false, weeks: [], percent: null }, warehouse: '', warehouseName: null,
  checks: [{ id: 'photo', label: 'At least one photo', ok: true, needed: true }, { id: 'category', label: 'A category', ok: false, needed: true }, { id: 'description', label: 'A description', ok: false, needed: false }],
  lowStockAt: 5, recent: { orders: 3, units: 4, sales: 400 }, ...change,
});

export const dashboard = (change: Partial<Dashboard> = {}): Dashboard => ({
  days: 30, from: '2026-11-19', to: '2026-12-18', currency: 'INR', open: true, sales: 1200, salesBefore: 1000, orders: 10, ordersBefore: 20, average: 120, averageBefore: 120, units: 14, refunded: 50,
  buyers: 8, newCustomers: 3, cancelled: 1, trend: [{ day: '2026-12-17', sales: 500, orders: 4 }, { day: '2026-12-18', sales: 700, orders: 6 }],
  byStatus: [{ value: 'paid', label: 'Paid', count: 10, sales: 1200 }], byChannel: [{ value: 'phone', label: 'Phone', count: 10, sales: 1200 }],
  topProducts: [{ product: 'p1', name: 'Cotton shirt', image: 'f1', units: 9, sales: 900 }], lowStock: [level()],
  todo: { pack: 2, ship: 0, deliver: 0, unpaid: 0, owed: 0, returns: 0, reviews: 0, out: 0, low: 1, expiring: 0, booking: 0, pickup: 0, delivery: 3, back: 0 }, ...change,
});

export const settings = (change: Partial<Settings> = {}): Settings => ({
  version: 4, shopName: 'Acme Shop', legalName: '', taxNumber: '', address: '', email: '', phone: '', website: '', invoiceNote: '', open: true, orderPrefix: 'ORD-', returnPrefix: 'RET-', skuPrefix: 'SKU-',
  pricesIncludeTax: true, shippingTax: 0, roundTotal: false, lowStockAt: 5, minOrder: 0, maxPerLine: 100, restockOnCancel: true, returnsOn: true, returnDays: 14, publishNeeds: ['photo', 'category'],
  loyaltyOn: false, spendPerPoint: 100, pointValue: 1, minPoints: 1, maxPointsPercent: 100,
  pageOn: false, tagline: '', seoTitle: '', seoDescription: '', sharePicture: '', announcement: '', whatsapp: '', socialLinks: [], codOn: true, codFee: 0, codMin: 0, codMax: 0, codBlocked: [], payLaterOn: false, payNote: '', holdDays: 0,
  shoppersCancel: true, reviewsOn: true, stockAlertsOn: true, customerEmails: false, teamEmail: '', onlineOn: false, onlinePercent: 0, onlineMinutes: 60, onlineRefunds: 'ask', codCode: '', phoneCountry: '', testOn: false, postcodesOnly: false, accountsOn: false, guestCheckout: true, creditOn: true, creditDays: 0,
  giftCardsOn: false, giftAmounts: [500, 1000], giftMin: 100, giftMax: 10000, giftDays: 365, giftMost: 5,
  referralsOn: false, referralReward: 'credit', referralAmount: 100, referralCoupon: '', referralFriendCoupon: '', referralMinOrder: 0, referralMessage: '',
  cartsOn: false, cartHours: 4, cartAgainHours: 24, cartMost: 1, cartCoupon: '', cartNudgeOn: false, cartNudgeMinutes: 10, cartNudgeSeconds: 8,
  dealSteps: [10, 20, 30], subscriptionsOn: false, subscriptionWeeks: [2, 4, 8], subscriptionPercent: 10,
  shippingOn: false, parcelWeight: 500, parcelLength: 20, parcelWidth: 15, parcelHeight: 10, pickupName: '', pickupPostcode: '', ...change,
});
