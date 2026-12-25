/** What the seller part of the shop's API answers (`/shop/vendors…`, `/shop/seller…`, see the portal README). Amounts are in whole units of the currency. */
import type { Address, Parcel } from '../api.ts';

export type Paper = { kind: string; number: string; note: string };
export type Profile = { legalName: string; taxId: string; website: string; about: string; logo?: string };
export type Link = { mode: string; name: string; trackingUrl: string; note: string; status: string; answer: string; at: string | null };
export type Rules = { agreement: string; version: number; papersNeeded: number; noticeDays: number; couriers: boolean };
export type SellerFigures = { orders: number; units: number; sales: number; commission: number; payout: number; open: number };
export type Seller = {
  id: string; name: string; status: string; users: string[]; commission: number; visible: boolean; profile: Profile; address: Address; papers: Paper[]; step: number;
  submittedAt: string | null; note: string; consent: { version: number; at: string; by: string } | null; reviewedAt: string | null; createdAt: string;
  history: Array<{ at: string; by: string; kind: string; text: string }>; connect: { courier: Link; gateway: Link };
  /** For staff. */
  staffNote?: string; reviewedBy?: string; figures?: SellerFigures; products?: number; rules?: Rules;
};
export type Counted<T> = { items: T[]; total: number; counts: Record<string, number> };

export type Request = {
  id: string; vendor: string; vendorName: string; kind: 'new' | 'change'; product: string; title: string; status: string; note: string; createdAt: string; createdBy: string;
  decidedAt: string | null; decidedBy: string; commission: number | null;
  input: { values: Record<string, unknown>; options?: Array<{ name: string; values: string[] }>; variants: Array<Record<string, unknown>>; warehouse?: string };
  /** Of a request for a change: the product as it is now. */
  current?: { record: { values: Record<string, unknown> } };
  /** The category and brand of the request, by name. */
  names?: { category?: string; brand?: string };
};
export type Place = {
  id: string; vendor: string; vendorName?: string; name: string; address: Address; email: string; pincodes: string[]; status: string; note: string; approvedBefore: boolean;
  decidedAt: string | null; decidedBy: string; codes?: number;
};
export type Removal = {
  id: string; vendor: string; vendorName: string; kind: 'product' | 'seller'; product: string; title: string; reason: string; status: string; requestedBy: string; requestedAt: string | null;
  decidedBy: string; decidedAt: string | null; note: string; noticeDays: number; dueAt: string | null; blocked: number; doneAt: string | null; openOrders: number;
};
export type Offer = { id: string; name: string; commission: number; from: string | null; until: string | null; all: boolean; vendors: string[]; active: boolean };

export type SellerLine = { product: string; title: string; sku: string; quantity: number; price: number; total: number };
export type Fulfil = { status: string; courier: string; tracking: string; url: string; note: string; at: string | null; by: string };
export type SellerOrder = {
  id: string; number: string; status: string; createdAt: string; customer: string; delivery: Address; lines: SellerLine[]; total: number; commission: number; payout: number;
  fulfil: Fulfil | null; canShip: boolean; cod: boolean; email?: string;
  /** One order alone says what its seller may do: the parcels they book, and whether they may change where it goes or cancel it. */
  parcels?: Parcel[]; can?: { address: boolean; cancel: boolean };
};
export type Dashboard = {
  all: SellerFigures; month: SellerFigures; toShip: number; products: number; commission: number;
  top: Array<{ product: string; name: string; units: number; sales: number }>; low: Array<{ product: string; name: string; stock: number }>;
};
export type SellerProduct = { id: string; name: string; status: string; sku: string; price: number | string | null; stock: number | string | null; stockStatus: string; waiting: boolean; /** They took it off the page themselves. */ paused: boolean };
export type Lookups = { categories: Array<{ id: string; name: string }>; brands: Array<{ id: string; name: string }>; places: Array<{ id: string; name: string }> };
/** A person of the organization, for the store managers page. `seller`: the name of the seller they belong to, or null. */
export type Member = { email: string; name: string; role: string; storeManager: boolean; seller: string | null };

export type PayoutLine = { id: string; number: string; at: string | null; sales: number; commission: number; payout: number };
export type Owed = { orders: PayoutLine[]; count: number; sales: number; commission: number; net: number };
export type Payout = {
  id: string; number: string; vendor: string; vendorName: string; payeeEmail: string; orders: PayoutLine[]; count: number; sales: number; commission: number; fee: number; net: number;
  currency: string; from: string | null; until: string | null; status: string; reference: string; note: string; createdBy: string; createdAt: string | null; paidAt: string | null; finance: string;
  history: Array<{ at: string; by: string; kind: string; text: string }>;
};
