/** The cart of the counter and what it costs. The same sums as the server's (`pricing.rs`), in whole minor units, so the
 * counter shows what the server will bill and a sale made offline carries the right total. */
import type { Catalog, Coupon, Item, TakenUp } from './api.ts';

export type CartLine = { item: Item; qty: number; discount: number };
export type Cart = { lines: CartLine[]; discount: { kind: 'percent' | 'amount'; value: number } | null; coupon: Coupon };
export type Priced = { subtotal: number; discount: number; tax: number; total: number; percent: number; lines: Array<{ total: number; tax: number }> };

export const emptyCart = (): Cart => ({ lines: [], discount: null, coupon: null });

const cents = (amount: number) => Math.round(amount * 100);
const share = (value: number, percent: number) => Math.round((value * percent) / 100);

/** Adds one of `item`, or one more of it when it is in the cart. */
export function addItem(cart: Cart, item: Item): Cart {
  const found = cart.lines.some((l) => l.item.id === item.id);
  const lines = found ? cart.lines.map((l) => (l.item.id === item.id ? { ...l, qty: l.qty + 1 } : l)) : [...cart.lines, { item, qty: 1, discount: 0 }];
  return { ...cart, lines };
}

/** The cart of a bill taken up again. Items that are no longer on sale are left out; `gone` counts them. */
export function takeUp(bill: TakenUp, items: Item[]): { cart: Cart; gone: number } {
  const lines = bill.lines.flatMap((l) => items.filter((i) => i.id === l.item).map((item) => ({ item, qty: l.qty, discount: l.discount })));
  return { cart: { lines, discount: bill.discount, coupon: bill.coupon }, gone: bill.lines.length - lines.length };
}

/** Sets a line's quantity; zero takes the line out. */
export function setQty(cart: Cart, id: string, qty: number): Cart {
  const lines = cart.lines.map((l) => (l.item.id === id ? { ...l, qty } : l)).filter((l) => l.qty > 0);
  return { ...cart, lines };
}

export function priceCart(cart: Cart, catalog: Pick<Catalog, 'taxes' | 'rules'>): Priced {
  const rows = cart.lines.map((l) => {
    const gross = share(cents(l.item.price), l.qty * 100);
    const off = share(gross, l.discount);
    const name = l.item.tax || catalog.rules.defaultTax;
    const tax = catalog.taxes.find((t) => t.name === name);
    return { gross, off, total: gross - off, rate: tax?.rate ?? 0, inclusive: tax?.inclusive ?? false, tax: 0 };
  });
  const subtotal = rows.reduce((sum, r) => sum + r.total, 0);
  const asked = cart.discount?.kind === 'percent' ? share(subtotal, cart.discount.value) : cents(cart.discount?.value ?? 0);
  const couponOff = cart.coupon && subtotal >= cents(cart.coupon.minBill) ? share(subtotal, cart.coupon.percent) : 0;
  const billOff = Math.min(subtotal, asked + couponOff);
  let left = billOff;
  rows.forEach((r, i) => {
    const part = i === rows.length - 1 || billOff === 0 ? left : share(billOff, (r.total * 100) / subtotal);
    const taken = Math.min(part, r.total, left);
    r.total -= taken;
    left -= taken;
    r.tax = r.inclusive ? r.total - share(r.total, 10_000 / (100 + r.rate)) : share(r.total, r.rate);
    if (!r.inclusive) r.total += r.tax;
  });
  const gross = rows.reduce((sum, r) => sum + r.gross, 0);
  const discount = rows.reduce((sum, r) => sum + r.off, 0) + billOff;
  return {
    subtotal: subtotal / 100, discount: discount / 100, tax: rows.reduce((sum, r) => sum + r.tax, 0) / 100, total: rows.reduce((sum, r) => sum + r.total, 0) / 100,
    percent: gross > 0 ? (discount * 100) / gross : 0, lines: rows.map((r) => ({ total: r.total / 100, tax: r.tax / 100 })),
  };
}
