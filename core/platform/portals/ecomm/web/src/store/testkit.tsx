/** Test data of the shop page, and a visit to one of its addresses. */
import { mockApi } from '@dashapp/platform-ui/testing';
import { render } from '@testing-library/react';
import type { Account, Facts, Item, ItemVariant, Listing, Order, ProductCard, Quote, ShownSection } from './api.ts';
import { StoreApp } from './StoreApp.tsx';

vi.setConfig({ testTimeout: 30_000 });

export const BASE = '/api/public/shop/acme';
export const GET = (path: string) => `GET ${BASE}${path}`;
export const POST = (path: string) => `POST ${BASE}${path}`;

export const facts = (change: Partial<Facts> = {}): Facts => ({
  name: 'Acme Store', logo: null, open: true, currency: 'EUR', tagline: 'Made by hand', seoTitle: '', seoDescription: '', sharePicture: '', announcement: '', email: '', phone: '', address: '', legalName: '', taxNumber: '', whatsapp: '',
  socialLinks: [], categories: [], brands: [], collections: [], pages: [], productTypes: [], returnReasons: [{ value: 'damaged', label: 'Damaged' }], topics: [{ value: 'order', label: 'Where is my order' }, { value: 'other', label: 'Something else' }], pricesIncludeTax: true, minOrder: 0,
  maxPerLine: 10, returnsOn: true, returnDays: 14, codOn: true, payLaterOn: false, payNote: '', reviewsOn: true, alertsOn: true,
  accountsOn: false, guestCheckout: true, creditOn: true, giftCardsOn: false, cartsOn: false, referralsOn: false, subscriptionsOn: false, dealsOn: false, testOn: false, onlineOn: false, onlinePercent: 0, codCode: false, occasion: null, nudge: null, links: { header: [], footer: [] }, languages: [], language: 'en', ...change,
});
export const category = (id: string, change: Partial<Facts['categories'][number]> = {}): Facts['categories'][number] => ({ id, slug: id, name: id.toUpperCase(), parent: null, description: null, image: null, menu: false, ...change });
export const group = (slug: string) => ({ slug, name: slug.toUpperCase(), description: null, image: null });

export const card = (change: Partial<ProductCard> = {}): ProductCard => ({
  id: 'p1', slug: 'mug', name: 'Mug', image: 'f1', price: 10, compareAtPrice: null, badge: null, rating: null, reviewCount: 0, brand: null, soldOut: false, variant: 'v1', from: false, ...change,
});
/** A section as the shop page gets it. */
export const shown = (change: Partial<ShownSection> = {}): ShownSection => ({ id: 's1', kind: 'text', title: '', text: '', button: '', link: '', look: 'grid', items: [], empty: false, ...change });
export const listing = (change: Partial<Listing> = {}): Listing => ({ items: [card()], total: 1, page: 1, pages: 1, price: { min: 5, max: 20 }, about: null, brands: [], types: [], filters: [], ...change });

export const variant = (change: Partial<ItemVariant> = {}): ItemVariant => ({ id: 'v1', sku: 'MUG', options: [], label: '', image: null, price: 10, compareAtPrice: null, soldOut: false, left: null, least: 1, most: 10, expiresOn: null, ...change });
export const item = (change: Partial<Item> = {}): Item => ({
  id: 'p1', slug: 'mug', name: 'Mug', badge: null, shortDescription: null, description: null, images: [], options: [], variants: [variant()],
  content: { highlights: [], specifications: [], questions: [], howToUse: '', care: '' }, facts: [], brand: null, path: [], returnable: true, returnDays: 14, video: null, rating: null, reviewCount: 0,
  seoTitle: null, seoDescription: null, related: [], structured: [], subscribe: null, ...change,
});
export const quote = (change: Partial<Quote> = {}): Quote => ({
  lines: [{ variant: 'v1', quantity: 2, gone: false, problem: null, slug: 'mug', title: 'Mug', image: null, price: 10, total: 20, least: 1, most: 5 }], subtotal: 20, total: 20, shippingRates: [],
  discount: 0, coupon: null, shipping: 0, shippingRate: null, shippingName: '', fee: 0, tax: 0, pricesIncludeTax: true, cod: { ok: true, why: null, fee: 0 }, ...change,
});
export const order = (change: Partial<Order> = {}): Order => ({
  number: 'ORD-1', status: 'pending', paymentStatus: 'unpaid', placedAt: '2026-12-01T10:00:00Z',
  lines: [{ product: 'p1', variant: 'v1', title: 'Mug', slug: 'mug', image: 'f1', quantity: 2, price: 10, total: 20, returnable: 0, review: false }],
  events: [{ at: '2026-12-01T10:00:00Z', kind: 'placed', text: 'Order placed' }], full: true, subtotal: 20, discount: 0, onlineOff: 0, code: null, shipping: 0, shippingName: '', fee: 0, tax: 0, pricesIncludeTax: true,
  total: 20, due: 20, payOnDelivery: true, payNote: null, courier: null, trackingNumber: null, trackingUrl: null, parcel: null, parcels: [], email: 'asha@example.com', city: 'Pune', canCancel: false, canReturn: false, returns: [], creditUsed: 0, test: false, toCredit: false, payNow: false, waitsUntil: null, refunding: 0,
  name: 'Asha Rao', phone: '98765 43210', delivery: { line1: '1 High Street', line2: '', city: 'Pune', region: '', postalCode: '411001', country: 'India' }, ...change,
});

export const home = { id: 'a1', label: 'Home', main: true, address: { name: 'Asha Rao', phone: '98765', line1: '1 High Street', line2: '', city: 'Pune', region: 'MH', postalCode: '411001', country: 'India' } };
export const account = (change: Partial<Account> = {}): Account => ({
  name: 'Asha Rao', email: 'asha@example.com', phone: '98765', marketing: false, addresses: [home], creditOn: true, credit: 0, points: null, pointsWorth: 0, password: false, referral: null, ...change,
});

/** What this browser kept from earlier. */
export const keep = (name: string, value: unknown) => window.localStorage.setItem(`shop.acme.${name}`, JSON.stringify(value));
export const kept = (name: string) => JSON.parse(window.localStorage.getItem(`shop.acme.${name}`)!) as unknown;

/** Opens an address of the shop page of "acme". */
export function visit(path: string, routes: Record<string, unknown> = {}, shop: Partial<Facts> = {}) {
  window.scrollTo = vi.fn() as unknown as typeof window.scrollTo;
  window.history.pushState({}, '', `/p/acme${path}`);
  const api = mockApi({ [GET('')]: facts(shop), ...routes });
  return { api, ...render(<StoreApp org="acme" />) };
}
export const here = () => window.location.pathname.replace('/p/acme', '') + window.location.search;
