/** What the shop page's API answers (`/api/public/shop/:org`, see the portal README). Amounts are in whole units of the currency. */
import { request } from '@dashapp/platform-ui';
import { createContext, useContext } from 'react';
import type { Address, Content, Pair, SavedAddress } from '../api.ts';
import type { ParcelStep } from '../parcel.tsx';
import type { StoredState } from './stored.ts';

export type Category = { id: string; slug: string; name: string; parent: string | null; description: string | null; image: string | null; menu: boolean };
export type Group = { slug: string; name: string; description: string | null; image: string | null };
export type ShopLink = { label: string; link: string };
/** Links the shop chose itself, besides what its categories and pages say. */
export type ShopLinks = { header: ShopLink[]; footer: Array<{ title: string; links: ShopLink[] }> };
export type Option = { value: string; label: string };
export type Facts = {
  /** The languages the page can be read in, none where the organization chose none, and the one it starts with. */
  languages: Array<{ code: string; name: string; nativeName: string; rtl: boolean }>; language: string;
  name: string; logo: string | null; open: boolean; currency: string; tagline: string; /** What the shop chose to say of itself to search engines and messengers; '' for its name, tagline and logo. */ seoTitle: string; seoDescription: string; sharePicture: string; announcement: string; email: string; phone: string; address: string;
  legalName: string; taxNumber: string; whatsapp: string; socialLinks: string[]; categories: Category[]; brands: Group[]; collections: Group[];
  pages: Array<{ slug: string; title: string; footer: boolean }>; productTypes: Option[]; topics: { value: string; label: string }[]; returnReasons: Option[]; pricesIncludeTax: boolean; minOrder: number;
  maxPerLine: number; returnsOn: boolean; returnDays: number; codOn: boolean; payLaterOn: boolean; payNote: string; reviewsOn: boolean; alertsOn: boolean;
  accountsOn: boolean; guestCheckout: boolean; creditOn: boolean; giftCardsOn: boolean; cartsOn: boolean; referralsOn: boolean; subscriptionsOn: boolean;
  /** Something is reduced. */
  dealsOn: boolean;
  /** Orders are only for trying the shop out. */
  testOn: boolean; occasion: Occasion | null; links: ShopLinks;
  /** Orders can be paid at the shop's gateway. */
  onlineOn: boolean;
  /** Percent off the products for paying online. */
  onlinePercent: number;
  /** Who pays at the door first proves the phone number with a code. */
  codCode: boolean;
  /** After how many quiet minutes a note about the cart shows, and for how many seconds. */
  nudge: { minutes: number; seconds: number } | null;
};
/** How the shop dresses up today. `background` and `logo` are pictures of the shop. */
export type Occasion = {
  name: string; greeting: string | null; announcement: string | null; colour: string | null; effect: string | null; background: string | null; logo: string | null;
};

/** A product in a list. `variant` is set when there is only one to buy; `from`: others cost more. */
export type ProductCard = {
  id: string; slug: string; name: string; image: string | null; price: number; compareAtPrice: number | null; badge: string | null; rating: number | null;
  reviewCount: number | null; brand: string | null; soldOut: boolean; variant: string | null; from: boolean;
};
export type HomeRow = { title: string; text: string | null; more: Record<string, string>; products: ProductCard[] };
/** One slide, banner or point of a section; `icon` is a name of Sections.tsx. */
export type ShownItem = { eyebrow: string; title: string; text: string; picture: string | null; phonePicture: string | null; icon: string; button: string; link: string };
export type SectionKind = 'slider' | 'banners' | 'products' | 'sale' | 'categories' | 'brands' | 'points' | 'text' | 'delivery';
/** A section of the first page or of the deals, with what its kind shows. `empty`: nothing is in it, so only the preview has it. */
export type ShownSection = {
  id: string; kind: SectionKind; title: string; text: string; button: string; link: string; look: 'grid' | 'row'; items: ShownItem[]; empty: boolean;
  /** Of products; `more` is the query of the whole list. */
  products?: ProductCard[]; more?: Record<string, string> | null;
  /** Of a sale: what is reduced by at least `off` percent, and when it ends. */
  tabs?: Array<{ off: number; products: ProductCard[] }>; until?: string | null;
  groups?: Array<{ slug: string; name: string; image: string | null }>;
  /** Of the delivery: free from this amount, and whether that holds wherever it goes. */
  amount?: number | null; everywhere?: boolean;
};
type Count = Option & { count: number };
export type Listing = {
  items: ProductCard[]; total: number; page: number; pages: number; price: { min: number | null; max: number | null };
  about: { slug: string; name: string; description: string | null; seoTitle: string | null; seoDescription: string | null } | null;
  brands: Count[]; types: Count[]; filters: Array<{ slug: string; name: string; values: Count[] }>;
};
export type Suggestions = { products: ProductCard[]; groups: Array<{ kind: 'category' | 'brand'; slug: string; name: string }> };

export type ItemVariant = {
  id: string; sku: string; options: string[]; label: string; image: string | null; price: number; compareAtPrice: number | null; soldOut: boolean; left: number | null;
  /** How many one order may hold, and the last day it is good. */
  least: number; most: number; expiresOn: string | null;
};
export type Item = {
  id: string; slug: string; name: string; badge: string | null; shortDescription: string | null; description: string | null; images: string[];
  options: Array<{ name: string; values: string[] }>; variants: ItemVariant[]; content: Content; facts: Pair[]; brand: { slug: string; name: string } | null;
  path: Array<{ slug: string; name: string }>; returnable: boolean; returnDays: number; video: { kind: 'frame' | 'file'; src: string } | null; rating: number | null; reviewCount: number | null;
  seoTitle: string | null; seoDescription: string | null; related: ProductCard[];
  /** What search engines read, as schema.org has it. */
  structured: unknown[];
  /** How often (in weeks) it can come again, and whole percent off. */
  subscribe: { weeks: number[]; percent: number } | null;
  /** Who sells it, when not the shop itself. */
  seller?: { name: string; slug: string } | null;
};
/** A seller's page on the shop. */
export type SellerPage = {
  name: string; slug: string; logo: string | null; about: string; website: string | null; since: string; rating: number | null; reviewCount: number; products: ProductCard[];
};
export type Reviews = {
  items: Array<{ id: string; name: string; rating: number; comment: string | null; verified: boolean; reply: string | null; at: string }>;
  stars: Record<string, number>; total: number; pages: number;
};

export type Rate = { id: string; name: string; amount: number; deliveryTime: string | null };
export type DeliveryAnswer = { delivers: boolean; rates: Rate[]; cod: boolean; place: string | null; days: number | null };
export type CartLine = {
  variant: string; quantity: number; gone: boolean; problem: string | null;
  slug?: string; title?: string; image?: string | null; price?: number; total?: number; least?: number; most?: number;
  /** Percent off because of a subscription. */
  subscribed?: number | null;
};
/** The cart as the server works it out. What depends on prices is missing while nothing in it can be ordered. */
export type Quote = {
  lines: CartLine[]; subtotal: number; total: number; shippingRates: Rate[]; problem?: string; couponProblem?: string; discount?: number; onlineOff?: number; coupon?: string | null;
  shipping?: number; shippingRate?: string | null; shippingName?: string; fee?: number; tax?: number; pricesIncludeTax?: boolean; delivers?: boolean;
  cod?: { ok: boolean; why: string | null; fee: number };
  /** The shopper's store credit, what of it is used, and what is left to pay. */
  credit?: number; creditUsed?: number; due?: number; deliveryDays?: number | null;
  /** From which amount delivery is free, what is missing, and whether that holds wherever the shop sends to. */
  freeDelivery?: { from: number; left: number; everywhere: boolean } | null;
};

export type OrderLine = {
  product: string; variant: string; title: string; slug: string | null; image: string | null; quantity: number; price: number; total: number; returnable: number; review: boolean;
};
/** A return of an order. `parcel`: the courier that fetches it at the customer, once one is booked. */
export type OrderReturn = {
  number: string; status: string; items: string; refundAmount: number | null;
  parcel: { status: string; courier: string; trackingNumber: string; trackingUrl: string; labelUrl: string; pickupAt: string; eta: string; steps: ParcelStep[] } | null;
};
export type Order = {
  number: string; status: string; paymentStatus: string; placedAt: string; lines: OrderLine[]; events: Array<{ at: string; kind: string; text: string }>; full: boolean;
  subtotal: number; discount: number; onlineOff: number; code: string | null; shipping: number; shippingName: string; fee: number; tax: number; pricesIncludeTax: boolean; total: number; due: number;
  payOnDelivery: boolean; payNote: string | null; courier: string | null; trackingNumber: string | null; trackingUrl: string | null; email: string; city: string;
  canCancel: boolean; canReturn: boolean; returns: OrderReturn[];
  /** It can be paid online now; until when its products are kept for that; what is on its way back to the card or account. */
  payNow: boolean; waitsUntil: string | null; refunding: number;
  name?: string; phone?: string; delivery?: Place; creditUsed: number; test: boolean;
  /** A refund can become store credit. */
  toCredit: boolean;
  /** The parcel, once a courier has it booked. */
  parcel: { status: string; courier: string; eta: string; steps: ParcelStep[]; /** The order is cancelled as soon as the courier keeps it. */ cancelling: boolean } | null;
  /** Each parcel of an order that goes out in several; empty for one. */
  parcels: Array<{
    number: string; status: string; courier: string; eta: string; steps: ParcelStep[]; cancelling: boolean; trackingNumber: string; trackingUrl: string; lines: Array<{ title: string; quantity: number }>;
  }>;
};

/** Who is signed in to the shop. `points` is null in a shop without points. */
export type Account = {
  name: string; email: string; phone: string | null; marketing: boolean; addresses: SavedAddress[]; creditOn: boolean; credit: number; points: number | null; pointsWorth: number;
  /** Whether a password was set beside the code from the email. */
  password: boolean;
  referral: {
    code: string; link: string; message: string; reward: number | null; minOrder: number; joined: number; bought: number; earned: number; welcome: string | null;
  } | null;
};
type Page<T> = { items: T[]; total: number; pages: number };
export type MyOrders = Page<{ number: string; status: string; paymentStatus: string; items: string; total: number; placedAt: string }>;
export type MyReturns = Page<{ number: string; orderNumber: string; status: string; items: string; refundAmount: number | null; openedAt: string }>;
export type MyCredit = Page<{ id: string; kind: string; amount: number; balance: number; order: string | null; until: string | null; at: string }> & {
  credit: number; ends: { until: string; amount: number } | null;
};
export type GiftOffer = {
  on: boolean; amounts: number[]; min: number; max: number; days: number; most: number; payNote: string;
  designs: Array<{ id: string; name: string; occasion: string | null; colour: string | null; image: string | null }>;
};
/** How the online payment of gift cards stands. */
export type GiftPay = {
  number: string; total: number; status: 'none' | 'waiting' | 'open' | 'checking' | 'paid' | 'failed' | 'ended' | 'cancelled'; url: string | null; online: boolean; payNote: string;
};
/** What shows that an order is the shopper's. */
export type Proof = { order: string; key?: string; email?: string; phone?: string };
/** How the online payment of an order stands. `waits`: the order counts only once it is paid. */
export type PayState = {
  number: string; status: 'none' | 'waiting' | 'open' | 'checking' | 'paid' | 'failed' | 'ended' | 'cancelled'; due: number; url: string | null; refused: boolean; until: string | null; waits: boolean;
};
/** A code that was sent to a phone number; it is typed in on `page`. */
export type PhoneState = { id: string; status: 'asked' | 'sent' | 'verified' | 'failed' | 'expired'; page: string | null };

export const PLACE_PARTS = ['line1', 'line2', 'city', 'region', 'postalCode', 'country'] as const;
export type Place = Record<(typeof PLACE_PARTS)[number], string>;
export type Contact = { name: string; email: string; phone: string; delivery: Place };
export const NOBODY: Contact = { name: '', email: '', phone: '', delivery: { line1: '', line2: '', city: '', region: '', postalCode: '', country: '' } };

/** The parts of a saved address the checkout asks for. */
export const placeOf = (a: Address): Place => Object.fromEntries(PLACE_PARTS.map((p) => [p, a[p]])) as Place;

/** A list of products: those of a category, a brand, a collection, or of words. */
export const listOf = (key: string, slug: string): string => `/shop?${new URLSearchParams({ [key]: slug }).toString()}`;

export const shopApi = (org: string): string => `/api/public/shop/${encodeURIComponent(org)}`;
export const post = <T>(path: string, body: unknown): Promise<T> => request<T>(path, { method: 'POST', body });

/** Leaves the shop page for another site. */
export const browser = { leave: (url: string): void => window.location.assign(url) };
export const payPath = (number: string): string => `/pay?order=${encodeURIComponent(number)}`;

/** The open shop, for every page of it. */
export type Shop = StoredState & { org: string; api: string; facts: Facts; money: (amount: number) => string; image: (id: string) => string;
  /** Who is signed in, null for a guest; `asking` until that is known. */
  account: Account | null; asking: boolean; setAccount: (account: Account | null) => void;
  /** The cart at the side of the page. */
  cartOpen: boolean; openCart: (open: boolean) => void;
};
export const ShopContext = createContext<Shop | null>(null);
export const useStore = (): Shop => useContext(ShopContext)!;

/** A key nobody can guess: whoever has it placed the order. */
export const newKey = (): string => Array.from(crypto.getRandomValues(new Uint8Array(24)), (n) => n.toString(16).padStart(2, '0')).join('');
