/** What the Counter POS server answers (`../../server/src/routes.rs`). Amounts are in the organization's currency, days `YYYY-MM-DD`. */

export type Item = { id: string; name: string; sku: string; price: number; unit: string; category: string; tax: string; diet?: string; soldOut?: boolean };
export type Tax = { name: string; rate: number; inclusive: boolean };
export type Register = { id: string; name: string; outlet: string };
export type Rules = {
  shopName: string; address: string; phone: string; taxNumber: string; defaultTax: string; discountLimit: number; requireShift: boolean;
  receiptFooter: string; orderLink: string; version: number;
  tableService: boolean; qrOrdering: boolean; payOnline: boolean; tellGuests: boolean; utcOffset: string; cashFloat: number; printer: string;
  counterQr: boolean; paper: '58' | '80'; autoReceipt: boolean;
};
export type Catalog = { items: Item[]; taxes: Tax[]; registers: Register[]; paymentTypes: string[]; rules: Rules; currency: string };

export type ShiftValues = {
  title: string; register: string; staff: string; status: 'open' | 'closed'; openedAt: string; openingCash: number; closedAt?: string;
  expectedCash?: number; closingCash?: number; variance: number; note?: string;
};
export type Shift = { id: string; version: number; values: ShiftValues; expected: number };

export type SaleLine = { item: string; name: string; unit: string; qty: number; price: number; gross: number; discount: number; taxName: string; rate: number; tax: number; total: number; returned?: number };
export type Payment = { type: string; amount: number; tendered: number; reference: string; gateway?: string };
export type SaleValues = {
  number: string; status: string; soldAt: string; customerName: string; customerPhone: string; subtotal: number; discount: number; tax: number; total: number;
  refunded: number; refunding?: number; cash: number; paymentType: string; coupon: string; approvedBy: string; offline: boolean; register: string; shift?: string; items: string;
};
export type Sale = {
  id: string; version: number; values: SaleValues; replay?: boolean;
  detail: { lines: SaleLine[]; payments: Payment[]; change: number; warnings: string[] };
  /** What can still go back to the online payment it came from. */
  onlineLeft?: number; rules?: Rules; refunds?: Array<{ id: string; values: Record<string, unknown> }>;
};

export type Coupon = { code: string; percent: number; minBill: number; perGuest?: number } | null;
export type Manager = { id: string; name: string };
/** A manager's yes: their staff id and PIN. */
export type Approval = { staff: string; pin: string };

/** One way a bill is paid, as the counter sends it. */
export type Pay = { type: string; amount: number; tendered?: number; reference?: string };

/** What the counter sends for a bill. */
export type Bill = {
  clientId: string; register: string; lines: Array<{ item: string; name?: string; qty: number; price?: number; discount: number }>;
  discount?: { kind: 'percent' | 'amount'; value: number }; coupon: string; payments: Pay[];
  customer: { name: string; phone: string; email: string }; approval?: Approval; offline?: boolean; soldAt?: string;
};

/** A payment by QR at the counter (`../../server/src/qr.rs`): the bill is in `sale` once it is paid. */
export type QrState = { id: string; status: 'waiting' | 'open' | 'paid' | 'failed' | 'ended' | 'review'; url: string; amount: number; sale: Sale | string };

/** A bill on hold in the list, and its cart when it is taken up (`../../server/src/holds.rs`). */
export type Held = { id: string; values: { number: string; label: string; items: string; total: number; heldBy: string; heldAt: string } };
export type TakenUp = { lines: Array<{ item: string; qty: number; discount: number }>; discount: { kind: 'percent' | 'amount'; value: number } | null; coupon: Coupon; customer: { name: string; phone: string } };

/** A page of the activity log (`../../server/src/activity.rs`); `next` is 0 on the last one. */
export type Log = { lines: Array<{ at: string; who: string; about: string; text: string; record: string }>; next: number };

/** The QR of every table, to print together. */
export type Stickers = { shop: string; tables: Array<{ url: string; table: string }>; missing: string[] };

/** A choice of the organization's list: its value and its name. */
export type Choice = { value: string; label: string };

/** One table or room on the floor (`../../server/src/service.rs`); `x` and `y` are percent of the plan. */
export type FloorTable = {
  id: string; version: number; name: string; area: string; kind: string; seats: number; x: number; y: number; status: string;
  orders: Array<{ id: string; number: string; status: string; total: number }>; due: number; since: string;
  calls: Array<{ id: string; kind: string; title: string; note: string }>;
};
export type Floor = { areas: Choice[]; tables: FloorTable[] };

/** A line of a food order (`../../server/src/orders.rs`): sent once it has a ticket, billed once it has a sale. */
export type OrderLine = { id: string; item: string; name: string; variant: string; modifiers: string[]; qty: number; price: number; note: string; station: string; ticket: string; sale: string; voided?: { reason: string; note: string; by: string; approvedBy: string; at: string } };
export type OrderValues = {
  number: string; kind: string; table?: string; status: string; origin: string; guestName?: string; guestPhone?: string; guests?: number; address?: string;
  note?: string; items?: string; total: number; coupon?: string; payment: string; sale?: string; rating?: number; ratingNote?: string; placedAt: string;
};
export type Order = { id: string; version: number; values: OrderValues; lines: OrderLine[]; pay: { status: string; url: string; amount: number } | null };

/** An item as the menu shows it (`../../server/src/menu.rs`). */
export type MenuItem = {
  id: string; name: string; description: string; price: number; category: string; station: string; onMenu: boolean; photo: string;
  variants: Array<{ name: string; price: number }>; modifiers: Array<{ name: string; price: number }>; from: string; to: string; now: boolean;
  diet?: string; soldOut?: boolean; rating?: Stars | null;
};
/** The stars guests gave: their average and how many gave some. */
export type Stars = { average: number; count: number };
export type Menu = { categories: Choice[]; items: MenuItem[]; currency: string; rating?: Stars | null };

/** A kitchen ticket on the screen (`../../server/src/kitchen.rs`). */
export type Ticket = { id: string; number: string; order: string; station: string; status: string; items: string[]; note: string; recalled: boolean; sentAt: string; minutes: number; table: string };
export type Board = { tickets: Ticket[]; done: Ticket[]; stations: Choice[]; paper: '58' | '80'; device?: { name: string; station: string } };

/** Today's orders (`orders::today`). */
export type Today = { orders: number; open: number; byStatus: Record<string, number>; byKind: Record<string, number>; takings: number; kitchenMinutes: number | null; rating: number | null; rated: number };

/** The live desk (`../../server/src/live.rs`). */
export type Live = {
  from: string; tables: { busy: FloorTable[]; count: number }; sales: { bills: number; takings: number; byHour: Array<{ hour: number; takings: number }> };
  kitchen: Ticket[]; calls: Array<{ id: string; kind: string; title: string; note: string; table: string }>; orders: Today;
};

/** One check before a shift opens (`../../server/src/checks.rs`). */
export type Check = { id: string; label: string; ok: boolean; problem: string };
