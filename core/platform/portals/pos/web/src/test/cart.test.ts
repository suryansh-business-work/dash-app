import { addItem, emptyCart, priceCart, setQty } from '../cart.ts';
import { cake, catalog, tea } from './fixtures.tsx';

const cat = catalog();

describe('the cart', () => {
  it('adds an item once and counts more of it, and takes a line out at zero', () => {
    let cart = addItem(emptyCart(), tea);
    cart = addItem(addItem(cart, cake), tea);
    expect(cart.lines.map((l) => [l.item.id, l.qty])).toEqual([['i1', 2], ['i2', 1]]);
    expect(setQty(cart, 'i1', 0).lines.map((l) => l.item.id)).toEqual(['i2']);
  });

  it('adds tax per line and shares a bill discount over the lines', () => {
    const cart = addItem(addItem(addItem(emptyCart(), tea), tea), cake);
    const plain = priceCart(cart, cat);
    expect(plain).toMatchObject({ subtotal: 450, tax: 10, total: 460, discount: 0, percent: 0 });
    const off = priceCart({ ...cart, discount: { kind: 'percent', value: 10 } }, cat);
    expect(off).toMatchObject({ discount: 45, percent: 10 });
    expect(off.lines.reduce((sum, l) => sum + l.total, 0)).toBeCloseTo(off.total, 2);
    expect(priceCart({ ...cart, discount: { kind: 'amount', value: 9999 } }, cat).total).toBe(0);
    const lineOff = priceCart({ ...cart, lines: cart.lines.map((l) => ({ ...l, discount: 50 })) }, cat);
    expect(lineOff.discount).toBe(225);
  });

  it('takes tax that is already in the price, and a coupon above its smallest bill', () => {
    const inclusive = { ...cat, taxes: [{ name: 'gst-5', rate: 5, inclusive: true }], rules: { ...cat.rules, defaultTax: 'gst-5' } };
    const cart = addItem(addItem(emptyCart(), tea), cake);
    expect(priceCart(cart, inclusive)).toMatchObject({ total: 350, tax: 16.66 });
    const coupon = { code: 'TEN', percent: 10, minBill: 100 };
    expect(priceCart({ ...cart, coupon }, cat).discount).toBe(35);
    expect(priceCart({ ...cart, coupon: { ...coupon, minBill: 1000 } }, cat).discount).toBe(0);
    expect(priceCart(emptyCart(), cat)).toMatchObject({ total: 0, percent: 0 });
  });
});
