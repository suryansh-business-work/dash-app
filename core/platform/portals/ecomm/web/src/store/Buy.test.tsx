import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { choose, click, dialog, type } from '../test/fixtures.tsx';
import { newKey, type Order } from './api.ts';
import { here, keep, kept, order, POST, quote, visit } from './testkit.tsx';

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

const CART = POST('/cart');
const two = [{ variant: 'v1', quantity: 2 }];

describe('the cart', () => {
  test('changes how many, and drops what is gone', async () => {
    keep('cart', [...two, { variant: 'v2', quantity: 1 }, { variant: 'old', quantity: 1 }]);
    const cup = { ...quote().lines[0]!, variant: 'v2', title: 'Cup' };
    const lines = [...quote().lines, cup, { variant: 'old', quantity: 1, gone: true, problem: 'No longer in the shop.' }];
    const { api } = visit('/cart', { [CART]: quote({ lines, problem: 'Some products cannot be ordered as they are.' }) });
    expect(await screen.findByText('No longer in the shop.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Go to the checkout' })).toBeDisabled();
    api.set(CART, quote({ tax: 1, lines: [...quote().lines, cup] }));
    click('Remove A product');
    expect(screen.queryByText('No longer in the shop.')).not.toBeInTheDocument();
    expect(await screen.findByRole('link', { name: 'Go to the checkout' })).toHaveAttribute('href', '/p/acme/checkout');
    expect(screen.getByText('Includes €1.00 tax')).toBeInTheDocument();
    const many = screen.getByRole('textbox', { name: 'Quantity of Mug' });
    click('Fewer: Quantity of Mug');
    expect(many).toHaveValue('1');
    expect(screen.getByRole('button', { name: 'Fewer: Quantity of Mug' })).toBeDisabled();
    fireEvent.change(many, { target: { value: '99' } });
    fireEvent.keyDown(many, { key: 'Enter' });
    expect(many).toHaveValue('5');
    fireEvent.change(many, { target: { value: 'x' } });
    fireEvent.keyDown(many, { key: 'a' });
    fireEvent.blur(many);
    expect(many).toHaveValue('5');
    const changed = [{ variant: 'v1', quantity: 5 }, { variant: 'v2', quantity: 1 }];
    expect(kept('cart')).toEqual(changed);
    await waitFor(() => expect(api.to(CART).at(-1)!.body).toEqual({ lines: changed, coupon: '' }));
    click('Remove Cup');
    click('Remove Mug');
    expect(await screen.findByText('Your cart is empty')).toBeInTheDocument();
  });

  test('a coupon is tried, used and taken off', async () => {
    keep('cart', two);
    const { api } = visit('/cart', { [CART]: quote({ couponProblem: 'There is no code NO.' }) });
    expect(await screen.findByText('There is no code NO.')).toBeInTheDocument();
    api.set(CART, quote({ coupon: 'TEN', discount: 2, total: 22, shippingName: 'Post', shipping: 3, fee: 1, tax: 2, pricesIncludeTax: false }));
    type('Coupon code', ' ten ');
    click('Use');
    expect(await screen.findByText('Discount (TEN)')).toBeInTheDocument();
    for (const text of ['- €2.00', '€3.00', 'Pay-on-delivery fee', 'Tax']) expect(screen.getByText(text)).toBeInTheDocument();
    expect(api.to(CART).at(-1)!.body).toMatchObject({ coupon: 'ten' });
    api.set(CART, quote());
    click('Remove the coupon');
    expect(await screen.findByLabelText('Coupon code')).toHaveValue('');
  });

  test('says when it cannot be worked out', async () => {
    keep('cart', two);
    const { api } = visit('/cart', { [CART]: { status: 429, body: { error: 'Too many requests.' } } });
    expect(await screen.findByText('Too many requests.')).toBeInTheDocument();
    api.set(CART, quote());
    click('Try again');
    expect(await screen.findByRole('link', { name: 'Mug' })).toBeInTheDocument();
    expect(screen.queryByText('Too many requests.')).not.toBeInTheDocument();
  });

  test('works in a browser that keeps nothing, or kept something broken', async () => {
    window.localStorage.setItem('shop.acme.cart', '{broken');
    const { unmount } = visit('/cart');
    expect(await screen.findByText('Your cart is empty')).toBeInTheDocument();
    act(() => {
      keep('cart', two);
      window.dispatchEvent(new Event('storage'));
    });
    expect(screen.getByRole('link', { name: 'Cart (2)' })).toBeInTheDocument();
    unmount();
    const blocked = () => { throw new Error('blocked'); };
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(blocked);
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(blocked);
    visit('/item/mug', { 'GET /api/public/shop/acme/products/mug': (await import('./testkit.tsx')).item() }, { reviewsOn: false });
    fireEvent.click(await screen.findByRole('button', { name: 'Add to cart' }));
    expect(screen.getByRole('link', { name: 'Cart (1)' })).toBeInTheDocument();
  });
});

describe('the checkout', () => {
  const ORDERS = POST('/orders');
  const rates = [{ id: 'r1', name: 'Post', amount: 0, deliveryTime: null }, { id: 'r2', name: 'Courier', amount: 4, deliveryTime: '2 days' }];
  const button = () => screen.getByRole('button', { name: 'Place the order' });
  const delivery = () => screen.getByRole('group', { name: 'Delivery address' });

  test('places one order and shows it', async () => {
    keep('cart', two);
    const { api } = visit('/checkout', {
      [CART]: quote({ shippingRates: rates, shippingRate: 'r1', shippingName: 'Post', delivers: true, cod: { ok: true, why: null, fee: 1 } }), [ORDERS]: { number: 'ORD-1', total: 20 }, [POST('/orders/find')]: order(),
    }, { payLaterOn: true, payNote: 'Account 12-34' });
    expect(await screen.findByText('2 x Mug')).toBeInTheDocument();
    type(/^Name/, 'Asha Rao');
    type(/^Email/, 'asha@example.com');
    type(/^Phone/, '98765 43210');
    type(/^Address \*/, '1 High Street', delivery());
    type(/^City/, 'Pune', delivery());
    type(/^Country/, 'India', delivery());
    fireEvent.click(screen.getByLabelText('The bill goes to another address'));
    type(/^City/, 'Delhi', screen.getByRole('group', { name: 'Billing address' }));
    fireEvent.click(screen.getByLabelText('Courier: €4.00'));
    fireEvent.click(screen.getByLabelText('Pay when it arrives (€1.00 more)'));
    expect(screen.getByText('Account 12-34')).toBeInTheDocument();
    type('Note to the shop', 'Ring twice');
    await waitFor(() => expect(button()).toBeEnabled());
    expect(api.to(CART).at(-1)!.body).toMatchObject({ shippingRate: 'r2', pay: 'delivery', delivery: { country: 'India' } });
    click('Place the order');
    expect(await screen.findByText(/The shop has your order/)).toBeInTheDocument();
    const sent = api.to(ORDERS)[0]!.body as Record<string, string>;
    expect(sent).toMatchObject({ lines: two, name: 'Asha Rao', pay: 'delivery', note: 'Ring twice', total: 20, billing: { city: 'Delhi' }, website: '' });
    expect(sent.key).toHaveLength(48);
    expect(here()).toBe('/track?order=ORD-1&new=1');
    expect(kept('cart')).toEqual([]);
    expect(kept('orders')).toEqual([{ number: 'ORD-1', key: sent.key }]);
    expect(kept('contact')).toMatchObject({ name: 'Asha Rao' });
    expect(api.to(POST('/orders/find'))[0]!.body).toEqual({ order: 'ORD-1', key: sent.key });
  });

  test('says what is missing and asks for the price again', async () => {
    keep('cart', two);
    const missing = { name: 'Fill this in.', 'delivery.city': 'Fill this in.', pay: 'Choose how you pay.', shippingRate: 'Choose how it is sent.' };
    const { api } = visit('/checkout', {
      [CART]: quote({ shippingRates: rates, shippingRate: null, cod: { ok: false, why: 'Only for orders from €50.00.', fee: 0 }, couponProblem: 'The code is over.' }), [ORDERS]: { status: 422, body: { error: 'Check the highlighted fields.', fields: missing } },
    });
    expect(await screen.findByText('Only for orders from €50.00.')).toBeInTheDocument();
    expect(screen.getByLabelText('Pay when it arrives')).toBeDisabled();
    expect(screen.getByText('The code is over.')).toBeInTheDocument();
    fireEvent.change(within(screen.getByRole('main')).getByLabelText('Website', { selector: 'input' }), { target: { value: 'spam' } });
    fireEvent.click(screen.getByLabelText('The bill goes to another address'));
    fireEvent.click(screen.getByLabelText('The bill goes to another address'));
    expect(screen.queryByRole('group', { name: 'Billing address' })).not.toBeInTheDocument();
    const before = api.to(CART).length;
    click('Place the order');
    expect(await screen.findByText('Check the highlighted fields.')).toBeInTheDocument();
    expect(screen.getAllByText('Fill this in.')).toHaveLength(2);
    expect(screen.getByText('Choose how you pay.')).toBeInTheDocument();
    expect(screen.getByText('Choose how it is sent.')).toBeInTheDocument();
    await waitFor(() => expect(api.to(CART).length).toBeGreaterThan(before));
    api.set(ORDERS, () => { throw new TypeError('No network.'); });
    await waitFor(() => expect(button()).toBeEnabled());
    fireEvent.submit(button().closest('form')!);
    fireEvent.submit(button().closest('form')!);
    expect(await screen.findByText('No network.')).toBeInTheDocument();
    expect(api.to(ORDERS)).toHaveLength(2);
    expect((api.to(ORDERS)[1]!.body as { key: string }).key).toBe((api.to(ORDERS)[0]!.body as { key: string }).key);
  });

  test('cannot go on without products, a way to pay, or an address the shop sends to', async () => {
    const { unmount } = visit('/checkout');
    expect(await screen.findByText('Put something in it first.')).toBeInTheDocument();
    unmount();
    keep('cart', two);
    const gone = { variant: 'v1', quantity: 2, gone: true, problem: 'Sold out.' };
    const second = visit('/checkout', { [CART]: quote({ lines: [gone], problem: 'The shop does not deliver to this address.', delivers: false, cod: undefined }) }, { codOn: false });
    expect(await screen.findByText('The shop does not deliver to this address.')).toBeInTheDocument();
    expect(screen.getByText('2 x A product: Sold out.')).toBeInTheDocument();
    expect(screen.getByText(/cannot be paid here yet/)).toBeInTheDocument();
    expect(button()).toBeDisabled();
    second.api.set(CART, { status: 500, body: { error: 'Broken.' } });
    type(/^City/, 'Pune', delivery());
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    second.unmount();
    const { api } = visit('/checkout', { [CART]: { status: 500, body: { error: 'Broken.' } } });
    expect(await screen.findByText('Broken.')).toBeInTheDocument();
    api.set(CART, quote({ cod: undefined }));
    click('Try again');
    expect(await screen.findByLabelText('Pay when it arrives')).toBeDisabled();
  });
});

describe('an order', () => {
  const FIND = POST('/orders/find');
  const own = (change: Partial<Order>, routes = {}) => {
    keep('orders', [{ number: 'ORD-1', key: 'k1' }]);
    return visit('/track?order=ORD-1', { [FIND]: order(change), ...routes });
  };

  test('is found with its number and who placed it', async () => {
    const { api } = visit('/track', { [FIND]: { status: 404, body: { error: 'We cannot find an order with these details.' } } });
    const form = await screen.findByRole('form', { name: 'Find an order' });
    type('Order number', 'ORD-1', form);
    type('Email', 'asha@example.com', form);
    type('Phone', '', form);
    click('Find the order', form);
    expect(await screen.findByText(/cannot find an order/)).toBeInTheDocument();
    api.set(FIND, order({ full: false, name: undefined, phone: undefined, delivery: undefined, email: 'a***@example.com', status: 'odd', payOnDelivery: false, due: 0 }));
    click('Find the order', form);
    expect(await screen.findByText(/Enter the email and the phone number/)).toBeInTheDocument();
    expect(api.to(FIND).at(-1)!.body).toEqual({ order: 'ORD-1', email: 'asha@example.com', phone: '' });
    expect(screen.getByText('Pune')).toBeInTheDocument();
    expect(screen.getByText('odd')).toBeInTheDocument();
    click('Look for another order');
    expect(await screen.findByRole('form', { name: 'Find an order' })).toBeInTheDocument();
  });

  test('this browser opens its own, and asks when it cannot', async () => {
    const { api, unmount } = own({}, { [FIND]: { status: 404, body: {} } });
    expect(await screen.findByLabelText('Order number')).toHaveValue('ORD-1');
    expect(api.to(FIND)[0]!.body).toEqual({ order: 'ORD-1', key: 'k1' });
    expect(screen.getByRole('link', { name: 'ORD-1' })).toHaveAttribute('href', '/p/acme/track?order=ORD-1');
    unmount();
    own({ payOnDelivery: false, payNote: 'Account 12-34', status: 'pending', events: order().events });
    expect(await screen.findByText(/€20.00 is still to be paid/)).toHaveTextContent('Account 12-34');
    expect(screen.getByText('Waiting for payment')).toBeInTheDocument();
  });

  test('on its way and delivered, with its returns', async () => {
    const gone = { product: 'p2', variant: 'v2', title: 'Old cup', slug: null, image: 'f1', quantity: 1, price: 5, total: 5, returnable: 0, review: false };
    const { unmount } = own({ status: 'shipped', discount: 2, trackingUrl: 'https://x.example/T1', trackingNumber: 'T1', courier: 'Own delivery' });
    expect(await screen.findByRole('link', { name: 'Follow the parcel' })).toHaveAttribute('href', 'https://x.example/T1');
    expect(screen.getByText(/Please have €20.00 ready/)).toBeInTheDocument();
    expect(screen.getByText('T1')).toBeInTheDocument();
    expect(screen.getByText('Discount')).toBeInTheDocument();
    unmount();
    own({ status: 'delivered', due: 0, canReturn: true, lines: [...order().lines, gone], returns: [{ number: 'RET-1', status: 'refunded', items: '1 x Mug', refundAmount: 10, parcel: null }, { number: 'RET-2', status: 'odd', items: '1 x Mug', refundAmount: null, parcel: null }] });
    expect(await screen.findByText('Old cup')).toBeInTheDocument();
    expect(screen.getByText('Money given back')).toBeInTheDocument();
    expect(screen.getByText('odd')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Send something back' })).not.toBeInTheDocument();
  });

  test('whoever can prove the order gets its invoice', async () => {
    const paper = {
      record: { createdAt: '2026-12-01T10:00:00Z', values: { number: 'ORD-1', customerName: 'Asha Rao', note: '', paid: 0, refunded: 0, due: 20 } }, shop: { shopName: 'Acme Store', legalName: 'Acme Ltd', taxNumber: 'T1', address: '', email: '', phone: '', website: '', invoiceNote: 'Thank you' },
      lines: [{ product: 'p1', variant: 'v1', name: 'Mug', options: '', title: 'Mug', sku: 'MUG', image: null, quantity: 2, price: 10, taxName: '', taxCode: '', taxRate: 0, gross: 20, off: 0, tax: 0, total: 20, returnable: true }],
      delivery: { name: 'Asha Rao', phone: '', line1: '1 High Street', line2: '', city: 'Pune', region: '', postalCode: '411001', country: 'India' }, billing: null,
      subtotal: 20, discount: 0, pointsUsed: 0, pointsWorth: 0, shipping: 0, shippingName: '', fee: 0, pricesIncludeTax: true, taxes: [], roundOff: { minus: false, amount: 0 }, total: 20, creditUsed: 0,
    };
    const { api, unmount } = own({}, { [POST('/orders/invoice')]: { status: 409, body: { error: 'A cancelled order has no invoice.' } } });
    fireEvent.click(await screen.findByRole('button', { name: 'Invoice' }));
    expect(await screen.findByText('A cancelled order has no invoice.')).toBeInTheDocument();
    api.set(POST('/orders/invoice'), paper);
    click('Invoice');
    const sheet = await screen.findByRole('article', { name: 'Invoice ORD-1' });
    expect(within(sheet).getByText('Acme Ltd')).toBeInTheDocument();
    // In the money of the shop, not of whoever looks.
    expect(within(sheet).getAllByText('€20.00').length).toBeGreaterThan(0);
    expect(api.to(POST('/orders/invoice'))[0]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' } });
    click('Close');
    await waitFor(() => expect(screen.queryByRole('article')).not.toBeInTheDocument());
    unmount();
    own({ full: false });
    await screen.findByText(/Enter the email and the phone number/);
    expect(screen.queryByRole('button', { name: 'Invoice' })).not.toBeInTheDocument();
  });

  test('a courier fetches a return at the customer', async () => {
    const parcel = { status: 'booked', courier: 'Steady', trackingNumber: 'R9', trackingUrl: 'https://x.example/R9', labelUrl: 'https://x.example/R9.pdf', pickupAt: 'Monday', eta: '', steps: [{ at: 'Today', text: 'Booked', place: '' }] };
    const back = { number: 'RET-1', status: 'approved', items: '1 x Mug', refundAmount: null, parcel };
    const { unmount } = own({ status: 'delivered', due: 0, returns: [back, { ...back, number: 'RET-2', parcel: { ...parcel, status: 'odd', trackingUrl: '', labelUrl: '', steps: [] } }] });
    expect(await screen.findByText('A courier fetches it · Steady · R9 · Comes on Monday')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the label: RET-1' })).toHaveAttribute('href', 'https://x.example/R9.pdf');
    expect(screen.getByRole('link', { name: 'Follow the courier: RET-1' })).toHaveAttribute('href', 'https://x.example/R9');
    expect(screen.getByText('Today · Booked')).toBeInTheDocument();
    expect(screen.getByText('odd')).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: /Follow the courier/ })).toHaveLength(1);
    unmount();
    own({ status: 'delivered', due: 0, returns: [{ ...back, status: 'received', parcel: { ...parcel, status: 'delivered' } }] });
    expect(await screen.findByText('Back at the shop')).toBeInTheDocument();
    expect(screen.getByText('A courier fetches it · Steady · R9')).toBeInTheDocument();
  });

  test('says where the courier has the parcel', async () => {
    const parcel = { status: 'out-for-delivery', courier: 'Steady', eta: 'Tomorrow', steps: [{ at: 'Today', text: 'Reached the hub', place: 'Pune' }], cancelling: false };
    const { unmount } = own({ status: 'shipped', parcel });
    expect(await screen.findByText('Out for delivery')).toBeInTheDocument();
    for (const text of ['Steady', 'Tomorrow', 'Today · Reached the hub · Pune']) expect(screen.getByText(text)).toBeInTheDocument();
    unmount();
    own({ status: 'shipped', parcel: { status: 'odd', courier: 'Steady', eta: '', steps: [], cancelling: false } });
    expect(await screen.findByText('odd')).toBeInTheDocument();
    expect(screen.queryByText('Where the parcel was')).not.toBeInTheDocument();
  });

  test('shows each parcel of an order that comes in several', async () => {
    const steps = [{ at: 'Today', text: 'Reached the hub', place: 'Pune' }];
    const sent = { number: 'ORD-1', status: 'in-transit', courier: 'Steady', eta: 'Tomorrow', steps, cancelling: false, trackingNumber: 'T1', trackingUrl: 'https://x.example/T1', lines: [{ title: 'Mug', quantity: 2 }] };
    const parcels = [sent, { ...sent, number: 'ORD-1-2', status: '', courier: '', eta: '', steps: [], trackingNumber: '', trackingUrl: '', cancelling: true, lines: [{ title: 'Bowl', quantity: 1 }, { title: 'Cup', quantity: 3 }] }];
    own({ status: 'paid', parcel: { ...sent }, parcels, trackingUrl: 'https://x.example/T1' });
    const list = await screen.findByRole('list', { name: 'Parcels' });
    const [first, second] = within(list).getAllByRole('listitem').filter((l) => l.parentElement === list);
    expect(first).toHaveTextContent('Steady · T1 · Expected Tomorrow');
    expect(first).toHaveTextContent('Today · Reached the hub · Pune');
    expect(second).toHaveTextContent('ORD-1-2Being prepared1 x Bowl, 3 x Cup');
    expect(screen.getAllByRole('link', { name: /Follow/ })).toHaveLength(1);
    expect(screen.getByRole('link', { name: 'Follow parcel ORD-1' })).toHaveAttribute('href', 'https://x.example/T1');
    expect(screen.getByText(/The order is being cancelled/)).toBeInTheDocument();
    expect(screen.queryByText('Expected')).not.toBeInTheDocument();
  });

  test('is cancelled once the courier keeps its parcels', async () => {
    const parcel = { status: 'booked', courier: 'Steady', eta: '', steps: [], cancelling: false };
    const first = { ...parcel, number: 'ORD-1', trackingNumber: '', trackingUrl: '', lines: [{ title: 'Mug', quantity: 1 }] };
    const parcels = [first, { ...first, number: 'ORD-1-2', cancelling: true }];
    own({ canCancel: true }, { [POST('/orders/cancel')]: order({ parcel, parcels }) });
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel the order' }));
    click('Cancel the order', await dialog());
    expect(await screen.findByText('The shop calls the parcel back.')).toBeInTheDocument();
    expect(screen.getByText(/The order is being cancelled\./)).toBeInTheDocument();
  });

  test('is cancelled', async () => {
    const { api } = own({ canCancel: true }, { [POST('/orders/cancel')]: order({ status: 'cancelled', due: 0 }) });
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel the order' }));
    click('Cancel', await dialog());
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    click('Cancel the order');
    const box = await dialog();
    type('Why (if you like)', 'Too late', box);
    click('Cancel the order', box);
    expect(await screen.findByText('The order was cancelled.')).toBeInTheDocument();
    expect(api.to(POST('/orders/cancel'))[0]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' }, note: 'Too late' });
    expect(screen.getByText('Cancelled')).toBeInTheDocument();
  });

  test('is sent back', async () => {
    const RETURN = POST('/orders/return');
    const line = { ...order().lines[0]!, returnable: 2 };
    const { api, unmount } = own({ status: 'delivered', canReturn: true, lines: [line] }, { [RETURN]: { status: 422, body: { error: 'Look again.', fields: { 'lines.0': 'Return 1 to 1 of Mug.' } } } });
    fireEvent.click(await screen.findByRole('button', { name: 'Send something back' }));
    let box = await dialog();
    expect(within(box).getByRole('textbox', { name: 'Send back Mug' })).toHaveValue('2');
    click('Ask for the return', box);
    expect(await within(box).findByText('Return 1 to 1 of Mug.')).toBeInTheDocument();
    expect(api.to(RETURN)[0]!.body).toMatchObject({ lines: [{ variant: 'v1', quantity: 2 }], why: null });
    api.set(RETURN, order({ status: 'delivered' }));
    click('Fewer: Send back Mug', box);
    await choose('Why', 'Damaged', box);
    type('Tell the shop more', 'A crack', box);
    click('Ask for the return', box);
    expect(await screen.findByText(/has your return/)).toBeInTheDocument();
    expect(api.to(RETURN)[1]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' }, lines: [{ variant: 'v1', quantity: 1 }], why: 'damaged', comments: 'A crack', toCredit: false, photos: [] });
    unmount();
    own({ status: 'delivered', canReturn: true, lines: [line, { ...line, variant: 'v2', title: 'Cup' }] });
    fireEvent.click(await screen.findByRole('button', { name: 'Send something back' }));
    box = await dialog();
    expect(within(box).getByRole('textbox', { name: 'Send back Cup' })).toHaveValue('0');
  });

  test('photos go with a return', async () => {
    const PHOTO = POST('/orders/photo');
    const RETURN = POST('/orders/return');
    const draw = vi.fn();
    // A browser draws pictures; here one of 2800 x 1400 becomes small enough at the second try.
    vi.stubGlobal('createImageBitmap', vi.fn((file: File) => (file.name === 'notes.txt' ? Promise.reject(new Error('no')) : Promise.resolve({ width: 2800, height: 1400 }))));
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ drawImage: draw } as never);
    const data = vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockReturnValue('data:image/jpeg;base64,QUJD').mockReturnValueOnce(`data:image/jpeg;base64,${'A'.repeat(240_000)}`);
    const line = { ...order().lines[0]!, returnable: 1 };
    const { api } = own({ status: 'delivered', canReturn: true, lines: [line] }, { [PHOTO]: { id: 'f9' }, [RETURN]: { status: 422, body: { error: 'Look again.', fields: { photos: 'Choose the photos once more.' } } } });
    fireEvent.click(await screen.findByRole('button', { name: 'Send something back' }));
    const box = await dialog();
    const add = (...names: string[]) => fireEvent.change(within(box).getByLabelText('Add photos', { selector: 'input' }), { target: { files: names.map((n) => new File(['x'], n)) } });
    const sent = () => within(within(box).getByRole('list', { name: 'Photos you send' })).getAllByRole('img').map((p) => p.getAttribute('alt'));
    add('crack.jpg', 'notes.txt');
    expect(await within(box).findByText('notes.txt is not a picture this browser can read.')).toBeInTheDocument();
    expect(sent()).toEqual(['crack.jpg']);
    expect(draw.mock.calls.map((c) => c.slice(3))).toEqual([[1400, 700], [1000, 500]]);
    expect(api.to(PHOTO)[0]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' }, photo: 'QUJD' });
    await waitFor(() => expect(within(box).getByText('Add photos')).toBeInTheDocument());
    api.set(PHOTO, { status: 429, body: { error: 'Try again later.' } });
    add('two.jpg', 'three.jpg');
    expect(await within(box).findByText('Try again later.')).toBeInTheDocument();
    expect(api.to(PHOTO)).toHaveLength(2);
    await waitFor(() => expect(within(box).getByText('Add photos')).toBeInTheDocument());
    api.set(PHOTO, { id: 'f10' });
    data.mockReturnValue(`data:image/jpeg;base64,${'A'.repeat(240_000)}`);
    add('2.jpg', '3.jpg', '4.jpg', '5.jpg', '6.jpg');
    expect(await within(box).findByText('Only 5 photos fit.')).toBeInTheDocument();
    await waitFor(() => expect(sent()).toEqual(['crack.jpg', '2.jpg', '3.jpg', '4.jpg', '5.jpg']));
    await waitFor(() => expect(within(box).queryByLabelText('Add photos', { selector: 'input' })).not.toBeInTheDocument());
    for (const n of [2, 3, 4, 5]) click(`Remove ${n}.jpg`, box);
    expect(sent()).toEqual(['crack.jpg']);
    add();
    await waitFor(() => expect(within(box).queryByText('Only 5 photos fit.')).not.toBeInTheDocument());
    await waitFor(() => expect(within(box).getByText('Add photos')).toBeInTheDocument());
    click('Ask for the return', box);
    expect(await within(box).findByText('Choose the photos once more.')).toBeInTheDocument();
    expect(api.to(RETURN)[0]!.body).toMatchObject({ photos: ['f9'] });
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  test('is reviewed', async () => {
    const REVIEW = POST('/orders/review');
    const { api } = own({ status: 'delivered', lines: [{ ...order().lines[0]!, review: true }] }, { [REVIEW]: order({ status: 'delivered' }) });
    fireEvent.click(await screen.findByRole('button', { name: 'Write a review: Mug' }));
    const box = await dialog();
    await choose('Stars', '4 stars', box);
    type('What do you think?', 'Good', box);
    click('Send the review', box);
    expect(await screen.findByText('Thank you for the review.')).toBeInTheDocument();
    expect(api.to(REVIEW)[0]!.body).toEqual({ proof: { order: 'ORD-1', key: 'k1' }, product: 'p1', rating: 4, comment: 'Good' });
    expect(screen.queryByRole('button', { name: 'Write a review: Mug' })).not.toBeInTheDocument();
  });
});

test('keys are long and never the same', () => {
  expect(newKey()).toMatch(/^[0-9a-f]{48}$/);
  expect(newKey()).not.toBe(newKey());
});
