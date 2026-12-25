import { mockApi, record } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { address, click, dialog, M, open, order, page, payment, SHOP } from '../test/fixtures.tsx';
import { OrdersPage } from './OrdersPage.tsx';

const ONE = `${SHOP}/orders/o1`;
const show = (path = '/o/acme/orders/o1', role: 'admin' | 'member' = 'admin') => open(<OrdersPage title="Orders" />, path, role);

describe('the list', () => {
  const rows = page([order().record, { ...order().record, id: 'o2', values: { ...order().record.values, number: 'ORD-1002' } }]);

  test('filters by tab, opens an order and starts a new one', async () => {
    const api = mockApi({ [`GET ${M('orders')}`]: rows, [`GET ${ONE}`]: order() });
    show('/o/acme/orders?selectedtab=on-delivery');
    fireEvent.click(await screen.findByText('ORD-1001'));
    expect(address()).toBe('/o/acme/orders/o1');
    const query = api.to(`GET ${M('orders')}`)[0]!.query;
    expect([query.get('f.status'), query.get('f.payOnDelivery')]).toEqual(['pending', 'true']);
    fireEvent.click(await screen.findByRole('button', { name: 'Orders' }));
    click('New order');
    expect(address()).toBe('/o/acme/orders/new');
    click('Cancel');
    expect(address()).toBe('/o/acme/orders');
  });

  test('moves ticked orders on and names those that cannot go', async () => {
    const api = mockApi({
      [`GET ${M('orders')}`]: rows, [`POST ${ONE}/status`]: order(), [`POST ${SHOP}/orders/o2/status`]: { status: 409, body: { error: 'It is not paid.' } },
    });
    show('/o/acme/orders');
    await screen.findByText('ORD-1001');
    const tick = (name: string) => fireEvent.click(screen.getByRole('checkbox', { name: `Select ${name}` }));
    tick('ORD-1001');
    click('Mark packed');
    click('Mark packed', await dialog());
    expect(await screen.findByText('Mark packed: 1')).toBeInTheDocument();
    expect(api.to(`POST ${ONE}/status`)[0]!.body).toEqual({ status: 'packed' });

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    tick('ORD-1001');
    tick('ORD-1002');
    click('Mark sent');
    expect(await screen.findByText('Mark sent: 2 orders?')).toBeInTheDocument();
    click('Mark sent', await dialog());
    expect(await screen.findByText('ORD-1002: It is not paid.')).toBeInTheDocument();
  });

  test('only failures: nothing is said to have worked', async () => {
    mockApi({ [`GET ${M('orders')}`]: rows, [`POST ${ONE}/status`]: { status: 409, body: { error: 'It is cancelled.' } } });
    show('/o/acme/orders');
    await screen.findByText('ORD-1001');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select ORD-1001' }));
    click('Mark delivered');
    click('Mark delivered', await dialog());
    expect(await screen.findByText('ORD-1001: It is cancelled.')).toBeInTheDocument();
    expect(screen.queryByText(/Mark delivered: \d$/)).not.toBeInTheDocument();
  });
});

describe('an order', () => {
  test('one from the shop page with a coupon says so', async () => {
    mockApi({ [`GET ${ONE}`]: order({ fromShopPage: true, subscription: 's1', coupon: 'XMAS', values: { discountCode: 'XMAS' } }) });
    show();
    expect(await screen.findByText('From the shop page')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Subscription' })).toHaveAttribute('href', '/o/acme/subscriptions/s1');
    expect(screen.getByText('Coupon')).toBeInTheDocument();
    expect(screen.getByText('XMAS')).toBeInTheDocument();
  });

  test('shows what was bought, its money, where it goes and what happened', async () => {
    mockApi({
      [`GET ${ONE}`]: order({
        values: {
          status: 'delivered', paymentStatus: 'partly-refunded', payOnDelivery: true, paid: 190, refunded: 20, due: 0, courier: 'other', trackingNumber: 'TR1', trackingUrl: 'https://track.example/TR1',
          shippedAt: '2026-12-02T10:00:00Z', deliveredAt: '2026-12-03T10:00:00Z',
        },
        billing: { name: 'Acme Corp', phone: '', line1: '', line2: '', city: '', region: '', postalCode: '', country: '' },
        pointsUsed: 5, pointsWorth: 5, onlineOff: 6, pointsEarned: 3, shippingName: 'Courier', shipping: 0, roundOff: { minus: true, amount: 0.4 },
        events: [{ at: '2026-12-01T10:00:00Z', kind: 'placed', text: 'Order placed', note: 'By phone', by: '' }, { at: '2026-12-02T10:00:00Z', kind: 'shipped', text: 'Sent', note: '', by: 'asha@acme.com' }],
        payments: [payment(), payment({ kind: 'refund', amount: 20 })],
        returns: [record({ number: 'RET-1', status: 'refunded' }, { id: 'r1' })],
      }),
    });
    show();
    expect(await screen.findByRole('heading', { name: 'ORD-1001' })).toBeInTheDocument();
    for (const text of ['Delivered', 'Pay on delivery', 'Free', '5 points', 'Rounding', 'Received', 'Given back', 'Acme Corp', 'By phone', 'GST 5 5% (in the price)']) expect(screen.getAllByText(text).length).toBeGreaterThan(0);
    expect(screen.getByRole('link', { name: 'TR1' })).toHaveAttribute('href', 'https://track.example/TR1');
    expect(screen.getByRole('link', { name: 'RET-1' })).toHaveAttribute('href', '/o/acme/returns/r1');
    expect(screen.getByRole('link', { name: 'Asha Rao' })).toHaveAttribute('href', '/o/acme/customers/c1');
    expect(screen.getAllByRole('listitem')[0]).toHaveTextContent('Sent');
    expect(screen.queryByRole('button', { name: 'Cancel order' })).not.toBeInTheDocument();
  });

  test('a walk-in order without address, contact or payments', async () => {
    const empty = { name: '', phone: '', line1: '', line2: '', city: '', region: '', postalCode: '', country: '' };
    mockApi({
      [`GET ${ONE}`]: order({
        values: { customer: null, customerName: 'Walk-in customer', email: null, trackingUrl: 'https://track.example/x' }, delivery: empty, events: [], lines: [{ ...order().lines[0]!, image: null }],
        pricesIncludeTax: false, roundOff: { minus: false, amount: 0.2 }, shippingName: 'Courier', shipping: 40, discount: 0,
      }),
    });
    show();
    expect(await screen.findByText('No address.')).toBeInTheDocument();
    expect(screen.getByText('Walk-in customer')).toBeInTheDocument();
    expect(screen.getByText('Nothing happened yet.')).toBeInTheDocument();
    expect(screen.getByText('No money came in yet.')).toBeInTheDocument();
    expect(screen.getByText('GST 5 5%')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Follow the parcel' })).toBeInTheDocument();
    expect(screen.queryByText('Discount')).not.toBeInTheDocument();
  });

  test('one that does not load can be tried again; an unknown address says so', async () => {
    const api = mockApi({ [`GET ${ONE}`]: { status: 404, body: { error: 'No such order.' } }, [`GET ${M('orders')}`]: page([]) });
    show();
    expect(await screen.findByText('No such order.')).toBeInTheDocument();
    api.set(`GET ${ONE}`, order());
    click('Try again');
    expect(await screen.findByRole('heading', { name: 'ORD-1001' })).toBeInTheDocument();
  });

  test('a wrong address leads back to the list', async () => {
    mockApi({ [`GET ${M('orders')}`]: page([]) });
    show('/o/acme/orders/o1/else');
    expect(screen.getByText('Page not found')).toBeInTheDocument();
    click('Back to the list');
    expect(await screen.findByText('No orders here.')).toBeInTheDocument();
  });

  test('a member gets no refund and no late return; an admin does', async () => {
    mockApi({ [`GET ${ONE}`]: order({ actions: { refund: true, lateReturn: true } }) });
    const { unmount } = show('/o/acme/orders/o1', 'member');
    await screen.findByRole('heading', { name: 'ORD-1001' });
    expect(screen.queryByRole('button', { name: 'Refund' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open a late return' })).not.toBeInTheDocument();
    unmount();
    show();
    expect(await screen.findByRole('button', { name: 'Refund' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open a late return' })).toBeInTheDocument();
  });
});

describe('the papers', () => {
  test('the invoice shows prices, tax codes and both addresses; print prints it', async () => {
    const print = vi.spyOn(window, 'print').mockImplementation(() => undefined);
    mockApi({
      [`GET ${ONE}`]: order({
        values: { note: 'Ring twice', paid: 100, due: 90 },
        delivery: { ...order().delivery, name: '' },
        shop: { shopName: 'Acme Shop', legalName: 'Acme Trading Ltd', taxNumber: 'T-1', address: 'Pune', email: 'shop@acme.com', phone: '1', website: 'https://acme.com', invoiceNote: 'Thank you' },
      }),
    });
    show();
    await screen.findByRole('heading', { name: 'ORD-1001' });
    click('Invoice');
    const paper = await dialog();
    for (const text of ['Acme Trading Ltd', 'Invoice', 'Tax code', '6105', 'Bill to', 'Thank you', 'Note: Ring twice', 'Still to pay']) expect(within(paper).getByText(text)).toBeInTheDocument();
    click('Print or save as PDF', paper);
    expect(print).toHaveBeenCalled();
    click('Close', paper);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  test('the packing slip has no prices', async () => {
    mockApi({ [`GET ${ONE}`]: order({ delivery: { name: '', phone: '', line1: '', line2: '', city: '', region: '', postalCode: '', country: '' }, values: { customerName: null } }) });
    show();
    await screen.findByRole('heading', { level: 1 });
    click('Packing slip');
    const paper = await dialog();
    expect(within(paper).getByText('Acme Shop')).toBeInTheDocument();
    expect(within(paper).queryByText('Price')).not.toBeInTheDocument();
    expect(within(paper).queryByText('Bill to')).not.toBeInTheDocument();
  });

  test('an invoice of a shop without a name or tax codes', async () => {
    mockApi({ [`GET ${ONE}`]: order({ lines: [{ ...order().lines[0]!, taxCode: '' }], shop: { shopName: '', legalName: '', taxNumber: '', address: '', email: '', phone: '', website: '', invoiceNote: '' } }) });
    show();
    await screen.findByRole('heading', { name: 'ORD-1001' });
    click('Invoice');
    const paper = await dialog();
    expect(within(paper).getByText('Your shop')).toBeInTheDocument();
    expect(within(paper).queryByText('Tax code')).not.toBeInTheDocument();
  });
});

