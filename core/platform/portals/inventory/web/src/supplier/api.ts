/** What the suppliers' page gets from the server (`../../../server/src/public.rs`). Amounts are in the currency next to them. */
export type Order = { id: string; number: string; status: string; total: number; currency: string; expectedOn: string; sentAt: string; confirmedAt: string | null; promisedOn: string | null };
export type Invoice = {
  id: string; number: string; label: string; order: string; status: string; amount: number; tax: number; currency: string; date: string; dueOn: string | null; sentAt: string; reason: string | null; paidOn: string | null;
  reference: string | null; file: string | null;
};
export type Me = { name: string; email: string; supplier: string; orders: Order[]; invoices: Invoice[] };
export type OrderLine = { id: string; label: string; unit: string; quantity: number; received: number; price: number; tax: number | null; total: number };
export type OrderPage = {
  order: Order & { tax: number | null; note: string | null; confirmedBy: string | null; supplierNote: string | null; place: string };
  lines: OrderLine[]; invoices: Invoice[];
};
