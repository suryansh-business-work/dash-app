/** What the shop's API answers (`/api/o/:org/shop/…`, see the portal README). Amounts are in whole units of the currency. */
import type { FileValue, PortalRecord } from '@dashapp/platform-ui';
import type { ParcelStep } from './parcel.tsx';

export type Address = {
  name: string; phone: string; line1: string; line2: string; city: string; region: string; postalCode: string; country: string;
};
export const ADDRESS_PARTS = ['name', 'phone', 'line1', 'line2', 'city', 'region', 'postalCode', 'country'] as const;
export const NO_ADDRESS: Address = { name: '', phone: '', line1: '', line2: '', city: '', region: '', postalCode: '', country: '' };

export type OrderLine = {
  product: string; variant: string; name: string; options: string; title: string; sku: string; image: string | null; quantity: number;
  price: number; taxName: string; taxCode: string; taxRate: number; gross: number; off: number; tax: number; total: number; returnable: boolean;
};
export type TimelineEvent = { at: string; kind: string; text: string; note: string; by: string };

/** The money of an order or of a quote. */
export type Figures = {
  subtotal: number; discount: number; pointsUsed: number; pointsWorth: number; onlineOff: number; pointsEarned: number; shipping: number; shippingName: string;
  /** The charge for paying on delivery. */
  fee: number; shippingTax: number; pricesIncludeTax: boolean; tax: number; taxes: Array<{ name: string; rate: number; taxable: number; tax: number }>;
  roundOff: { minus: boolean; amount: number }; total: number;
  /** What of the total is paid with store credit. */
  creditUsed: number;
};
export type Quote = Figures & {
  /** What is left to pay after store credit. */
  due: number;
  lines: Array<OrderLine & { left: number; short: boolean }>;
  shippingRates: Array<{ id: string; name: string; amount: number; deliveryTime: string | null }>;
};
export type Shop = {
  shopName: string; legalName: string; taxNumber: string; address: string; email: string; phone: string; website: string; invoiceNote: string;
};
/** What one courier asks for a parcel; `cod`: it collects money at the door. */
export type CourierPrice = { courier: string; name: string; price: number; days: number | null; cod: boolean; recommended: boolean };
/** The parcel of an order at a courier. `on`: the shop books couriers. */
export type Parcel = {
  on: boolean;
  /** Its place among the parcels of the order, its own number, and where it is fetched; '' in a shop without warehouses. */
  n: number; number: string; warehouse: string; lines: Array<{ title: string; sku: string; quantity: number }>;
  /** '' before anything was booked; the others have their names in parcel.tsx. */
  status: string; text: string; courier: string; awb: string; trackingUrl: string; labelUrl: string; pickupAt: string; eta: string; price: number | null; currency: string;
  steps: ParcelStep[]; error: string;
  /** What the courier was asked and did not answer yet. */
  waiting: string | null;
  /** Grams and whole centimetres. */
  size: { weight: number; length: number; width: number; height: number };
  /** What is paid at the door. */
  collect: number;
  prices: { currency: string; rates: CourierPrice[] } | null;
  /** The order is cancelled as soon as the courier says the parcel stays. */
  cancelling: boolean;
  can: Record<'rates' | 'book' | 'label' | 'track' | 'cancel' | 'answer', boolean>;
};
export type OrderAction = 'change' | 'contact' | 'pack' | 'ship' | 'deliver' | 'track' | 'cancel' | 'pay' | 'refund' | 'return' | 'lateReturn';
export type Order = Figures & {
  record: PortalRecord; lines: OrderLine[]; delivery: Address; billing: Address | null; discountKind: 'amount' | 'percent'; discountValue: number;
  shippingRate: string | null;
  /** The code of the coupon the discount comes from. */
  coupon: string | null; fromShopPage: boolean; events: TimelineEvent[]; actions: Record<OrderAction, boolean>; refundable: number;
  /** What of it can go back as money; the rest was store credit and stays it. */
  refundableMoney: number;
  /** The customer's store credit; `creditOn`: the order has a customer who can have some. */
  credit: number; creditOn: boolean;
  /** Only for trying the shop out. */
  test: boolean;
  /** The subscription it was ordered for. */
  subscription: string | null;
  payments: PortalRecord[]; returns: PortalRecord[]; shop: Shop; parcel: Parcel;
  /** Its online payments and refunds, the most the gateway can send back at once, and what is on its way back. */
  online: Try[]; toOriginal: number; refunding: number;
  /** Until when it waits to be paid online; nobody heard of the order yet. */
  waitsUntil: string | null;
  /** The others of an order whose products lie in several warehouses. */
  otherParcels: Parcel[];
};
/** One page to pay on at the gateway, or one refund through it. */
export type Try = {
  id: string; kind: 'payment' | 'refund'; order: string; orderNumber: string; name: string; email: string; amount: number; currency: string; status: string; provider: string;
  /** Their numbers at the gateway. */
  payment: string | null; refund: string | null;
  method: string; error: string;
  /** What of a payment went back. */
  back: number; return: string | null; events: TimelineEvent[]; createdAt: string; updatedAt: string; endsAt: string | null;
  /** The gateway has not said its last word; a refund it did not make can be sent once more. */
  canAsk: boolean; canRetry: boolean;
};
export const parcelsOf = (order: Order): Parcel[] => [order.parcel, ...order.otherParcels];

export type ParcelCase = 'booking' | 'pickup' | 'delivery' | 'back';
/** A parcel that waits for somebody. `id` is the parcel's: an order can go out in several, and `n` says which this is. `since`: when it got its status, in milliseconds. */
export type Need = {
  id: string; order: string; n: number; number: string; customerName: string; phone: string | null; city: string | null; total: number; payOnDelivery: boolean; orderStatus: string; case: ParcelCase;
  status: string; text: string; error: string; courier: string; awb: string; trackingUrl: string; since: number; waiting: string | null;
};
/** How the courier connection in Integrations stands. `low`: the last thing said about a wallet that runs out. */
export type CourierLine = { state: string; message: string; provider: string; low: { text: string; at: number } | null };
export type Needs = { items: Need[]; total: number; counts: Record<ParcelCase, number>; courier: CourierLine | null };
/** What became of one of many orders; `done`: what was asked of it, such as its label. */
export type SentOrder = { id: string; n: number; number: string; ok: boolean; error?: string; done?: unknown };

export type CodStage = 'on-the-way' | 'with-courier' | 'received';
export type CodOrder = {
  id: string; number: string; customerName: string; status: string; stage: CodStage; amount: number; courier: string; trackingNumber: string | null; shippedAt: string | null; deliveredAt: string | null;
  units: number; reference: string; receivedOn: string;
};
export type CodLedger = { items: CodOrder[]; total: number; totals: Record<CodStage, { orders: number; amount: number }>; days: number };
export type CodPayout = { id: string; reference: string; date: string; amount: number; received: number; kept: number; orders: Array<{ id: string; number: string; amount: number }>; note: string; by: string; at: string };

/** A coupon from Marketing with what the shop says it counts for. */
export type Coupon = {
  record: PortalRecord; rules: Record<'products' | 'categories' | 'brands' | 'collections', Array<{ id: string; name: string }>>; mostOff: number; firstOrder: boolean; forAll: boolean;
  orders: number; sales: number; given: number;
};

export type ReturnLine = { product: string; variant: string; title: string; sku: string; image: string | null; quantity: number; amount: number; restocked: number };
export type Return = {
  record: PortalRecord; lines: ReturnLine[]; events: TimelineEvent[]; worth: number;
  /** The customer wants store credit instead of the money. */
  toCredit: boolean;
  /** The gateway can send the money back. */
  toOriginal: boolean;
  /** The courier that fetches the goods from the customer; `from`: where, while one can be booked. */
  parcel: Omit<Parcel, 'lines' | 'n' | 'warehouse'> & { from: Address | null; warehouse: string | null };
  actions: Record<'approve' | 'reject' | 'receive' | 'refund' | 'close', boolean>;
};

export type Customer = {
  record: PortalRecord; orders: PortalRecord[]; returns: PortalRecord[]; reviews: PortalRecord[]; points: PortalRecord[]; pointsWorth: number; loyaltyOn: boolean;
  credit: number; creditLog: CreditEntry[]; addresses: SavedAddress[];
};
/** An address a customer keeps in their account. */
export type SavedAddress = { id: string; label: string; address: Address; main: boolean };

/** One change of somebody's store credit; what was taken has a minus. */
export type CreditEntry = {
  id: string; customer: string; customerName: string; kind: string; amount: number; balance: number; order: string | null; note: string; until: string | null; by: string; at: string;
};
/** `moved`: what came and went in the last 30 days, by kind. */
export type CreditLog = { items: CreditEntry[]; total: number; outstanding: number; holders: number; moved: Record<string, number> };

export type GiftCard = {
  id: string; number: string; purchase: string; amount: number; status: string; last4: string | null; design: string | null; toName: string; toEmail: string; message: string;
  fromName: string; fromEmail: string; sendOn: string | null; until: string | null; method: string | null; events: Array<{ at: string; by: string; text: string }>;
  customer: string | null; customerName: string | null; createdAt: string;
};
export type GiftCards = { items: GiftCard[]; total: number; figures: Record<string, { count: number; amount: number }>; on: boolean };
export type GiftCardView = GiftCard & { designName: string | null; others: Array<{ id: string; number: string; status: string }> };

export type Referral = {
  id: string; referrer: string; referrerName: string; friend: string; friendName: string; status: string; order: string | null; value: number; amount: number; coupon: string;
  why: string; createdAt: string; doneAt: string | null;
};
export type Referrals = {
  items: Referral[]; total: number; friends: number; bought: number; refused: number; conversion: number; value: number; given: number;
  top: Array<{ customer: string; name: string; friends: number; rewarded: number; value: number; amount: number }>; on: boolean;
  months: Array<{ month: string; joined: number; bought: number; given: number }>; codes: number; idle: number; waiting: number; rewarded: number;
};

export type LeftCart = {
  id: string; email: string; customer: string | null; name: string; lines: Array<{ title: string; quantity: number; total: number }>; value: number; status: string; reminders: number;
  remindedAt: string | null; order: string | null; touchedAt: string;
};
export type LeftCarts = { items: LeftCart[]; total: number; open: number; openValue: number; recovered: number; recoveredValue: number; on: boolean; hours: number; /** How many reminders one cart gets. */ most: number };

export type Postcode = { id: string; code: string; area: string; city: string; region: string; days: number; cod: boolean; active: boolean; updatedAt: string; updatedBy: string };
export type Postcodes = { items: Postcode[]; total: number; only: boolean; cities: Array<{ city: string; count: number }> };
export type PostcodeInput = Pick<Postcode, 'code' | 'area' | 'city' | 'region' | 'days' | 'cod' | 'active'>;

export type Variant = {
  id: string; sku: string; barcode: string; options: string[]; label: string; price: number; compareAtPrice: number | null; cost: number | null;
  weight: number | null; length: number | null; width: number | null; height: number | null; image: string | null; active: boolean; stock: number;
  /** Of what is on the shelf now. */
  batch: string; madeOn: string | null; expiresOn: string | null; expired: boolean;
  /** How many one order may hold. */
  least: number | null; most: number | null;
};
/** The last 30 days of a product. `rate`: pieces sold for every hundred openings of its page. */
export type Activity = {
  days: Array<{ day: string; views: number; units: number; sales: number; in: number; out: number }>; changes: Array<{ at: string; by: string; what: string[] }>;
  views: number; units: number; sales: number; in: number; out: number; rate: number;
};
/** What a product has of one of the shop's filters. */
export type Facet = { filter: string; values: string[] };
export type Pair = { name: string; value: string };
export type Content = { highlights: string[]; specifications: Pair[]; questions: Pair[]; howToUse: string; care: string };
/** Whether shoppers can get it again every few weeks. No weeks, or a null percent: those of the shop. */
export type Subscribe = { on: boolean; weeks: number[]; percent: number | null };
export type Product = {
  record: PortalRecord; options: Array<{ name: string; values: string[] }>; variants: Variant[]; content: Content; facets: Facet[]; subscribe: Subscribe;
  /** Where it lies; '' is the main warehouse, whose name `warehouseName` says then. */
  warehouse: string; warehouseName: string | null;
  checks: Array<{ id: string; label: string; ok: boolean; needed: boolean }>; lowStockAt: number;
  recent?: { orders: number; units: number; sales: number };
};
/** What the AI writer suggests. */
export type Texts = Content & { shortDescription: string; description: string; seoTitle: string; seoDescription: string };

export type Level = {
  product: string; name: string; status: string; variant: string; label: string; sku: string; barcode: string; price: number; stock: number;
  lowStockAt: number; state: string; backorder: boolean; image: string | null;
  batch: string; expiresOn: string | null; expired: boolean;
};
export type Levels = { items: Level[]; total: number };

export type Loyalty = {
  on: boolean; members: number; outstanding: number; worth: number; earned: number; used: number; givenBack: number; takenBack: number; adjusted: number;
  top: PortalRecord[]; programs: Programs;
};
/** What the shop owes its customers, and what to look at. */
export type Programs = {
  months: Array<{ month: string; earned: number; used: number }>; credit: number; creditHolders: number; giftCards: number; giftCardCount: number; owed: number;
  insights: Array<{ tone: 'warning' | 'info' | 'good'; text: string }>;
};

type Slice = { value: string; label: string; count: number; sales: number };
export type TodoKey = 'pack' | 'ship' | 'deliver' | 'unpaid' | 'owed' | 'returns' | 'reviews' | 'out' | 'low' | 'expiring' | 'booking' | 'pickup' | 'delivery' | 'back';
export type Dashboard = {
  days: number; from: string; to: string; currency: string; open: boolean; sales: number; salesBefore: number; orders: number; ordersBefore: number;
  average: number; averageBefore: number; units: number; refunded: number; buyers: number; newCustomers: number; cancelled: number;
  trend: Array<{ day: string; sales: number; orders: number }>; byStatus: Slice[]; byChannel: Slice[];
  topProducts: Array<{ product: string; name: string; image: string | null; units: number; sales: number }>; lowStock: Level[]; todo: Record<TodoKey, number>;
};

export type Settings = {
  version: number; shopName: string; legalName: string; taxNumber: string; address: string; email: string; phone: string; website: string; invoiceNote: string;
  open: boolean; orderPrefix: string; returnPrefix: string; skuPrefix: string; pricesIncludeTax: boolean; shippingTax: number; roundTotal: boolean;
  lowStockAt: number; minOrder: number; maxPerLine: number; restockOnCancel: boolean; returnsOn: boolean; returnDays: number; publishNeeds: string[];
  loyaltyOn: boolean; spendPerPoint: number; pointValue: number; minPoints: number; maxPointsPercent: number;
  pageOn: boolean; tagline: string; seoTitle: string; seoDescription: string; sharePicture: string; announcement: string; whatsapp: string; socialLinks: string[]; codOn: boolean; codFee: number; codMin: number; codMax: number;
  codBlocked: string[]; payLaterOn: boolean; payNote: string; holdDays: number; shoppersCancel: boolean; reviewsOn: boolean; stockAlertsOn: boolean;
  customerEmails: boolean; teamEmail: string;
  /** Paying at the gateway; how refunds go back through it; the code for paying at the door, and the country of phone numbers without one. */
  onlineOn: boolean; onlinePercent: number; onlineMinutes: number; onlineRefunds: 'off' | 'ask' | 'auto'; codCode: '' | 'sms' | 'whatsapp'; phoneCountry: string;
  testOn: boolean; postcodesOnly: boolean; accountsOn: boolean; guestCheckout: boolean; creditOn: boolean; creditDays: number;
  giftCardsOn: boolean; giftAmounts: number[]; giftMin: number; giftMax: number; giftDays: number; giftMost: number;
  referralsOn: boolean; referralReward: 'credit' | 'coupon'; referralAmount: number; referralCoupon: string; referralFriendCoupon: string; referralMinOrder: number; referralMessage: string;
  cartsOn: boolean; cartHours: number; cartAgainHours: number; cartMost: number; cartCoupon: string; cartNudgeOn: boolean; cartNudgeMinutes: number; cartNudgeSeconds: number;
  /** Subscribe and save: how often (in weeks), and whole percent off. */
  /** The tabs of the deals page: at least so many percent off. */
  dealSteps: number[];
  subscriptionsOn: boolean; subscriptionWeeks: number[]; subscriptionPercent: number;
  shippingOn: boolean; parcelWeight: number; parcelLength: number; parcelWidth: number; parcelHeight: number; pickupName: string; pickupPostcode: string;
};

/** What became of each product of a change to many. */
export type BulkResult = { id: string; name?: string; ok: boolean; error?: string };
/** A CSV file of parcels that was read: how many variants changed, and the rows that were left out. */
export type ParcelResult = { changed: number; same: number; problems: Array<{ row: number; sku: string; problem: string }> };

export type CollectionProduct = { id: string; name: string; price: number; status: string; image: string | null };
export type Found = { products: CollectionProduct[]; total: number };
export type Collection = Found & { record: PortalRecord };

/** A record's value as text ('' for none). */
export const text = (record: Pick<PortalRecord, 'values'>, key: string): string => {
  const value = record.values[key];
  return value === null || value === undefined ? '' : String(value);
};
export const num = (record: Pick<PortalRecord, 'values'>, key: string): number => Number(record.values[key] ?? 0);
export const yes = (record: PortalRecord, key: string): boolean => record.values[key] === true;
export const photosOf = (record: PortalRecord, field = 'images'): FileValue[] => (record.values[field] ?? []) as FileValue[];

/** An amount typed with at most two decimals. */
export const isAmount = (value: string): boolean => /^\d{1,10}(\.\d{1,2})?$/.test(value.trim());
/** A whole number from 0. */
export const isCount = (value: string): boolean => /^\d{1,9}$/.test(value.trim());
/** A text with one thing per line as a list, without the empty ones. */
export const linesOf = (value: string): string[] => value.split('\n').map((l) => l.trim()).filter(Boolean);
/** Numbers typed with commas, blanks or new lines between them. */
export const numbersOf = (value: string): string[] => value.split(/[\s,]+/).filter(Boolean);
