/** What the Counter POS server answers (`../../server/src/routes.rs`). Amounts are in the organization's currency, days `YYYY-MM-DD`. */

export type Item = { id: string; name: string; sku: string; price: number; unit: string; category: string; tax: string };
export type Tax = { name: string; rate: number; inclusive: boolean };
export type Register = { id: string; name: string; outlet: string };
export type Rules = {
  shopName: string; address: string; phone: string; taxNumber: string; defaultTax: string; discountLimit: number; requireShift: boolean;
  receiptFooter: string; orderLink: string; version: number;
};
export type Catalog = { items: Item[]; taxes: Tax[]; registers: Register[]; paymentTypes: string[]; rules: Rules; currency: string };

export type ShiftValues = {
  title: string; register: string; staff: string; status: 'open' | 'closed'; openedAt: string; openingCash: number; closedAt?: string;
  expectedCash?: number; closingCash?: number; variance: number; note?: string;
};
export type Shift = { id: string; version: number; values: ShiftValues; expected: number };

export type SaleLine = { item: string; name: string; unit: string; qty: number; price: number; gross: number; discount: number; taxName: string; rate: number; tax: number; total: number };
export type Payment = { type: string; amount: number; tendered: number; reference: string };
export type SaleValues = {
  number: string; status: string; soldAt: string; customerName: string; customerPhone: string; subtotal: number; discount: number; tax: number; total: number;
  refunded: number; cash: number; paymentType: string; coupon: string; approvedBy: string; offline: boolean; register: string; shift?: string; items: string;
};
export type Sale = {
  id: string; version: number; values: SaleValues; replay?: boolean;
  detail: { lines: SaleLine[]; payments: Payment[]; change: number; warnings: string[] };
  rules?: Rules; refunds?: Array<{ id: string; values: Record<string, unknown> }>;
};

export type Coupon = { code: string; percent: number; minBill: number } | null;
export type Manager = { id: string; name: string };

/** One way a bill is paid, as the counter sends it. */
export type Pay = { type: string; amount: number; tendered?: number; reference?: string };

/** What the counter sends for a bill. */
export type Bill = {
  clientId: string; register: string; lines: Array<{ item: string; name?: string; qty: number; price?: number; discount: number }>;
  discount?: { kind: 'percent' | 'amount'; value: number }; coupon: string; payments: Pay[];
  customer: { name: string; phone: string; email: string }; approval?: { staff: string; pin: string }; offline?: boolean; soldAt?: string;
};
