import { mockApi } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import type { Order } from '../api.ts';
import { address, choose, click, dialog, home, line, open, order, parcel, payment, returned, SHOP, tried, type } from '../test/fixtures.tsx';
import { OrdersPage } from './OrdersPage.tsx';

const ONE = `${SHOP}/orders/o1`;
/** Opens the order and the dialog behind a button. */
async function start(data: Order, button: string, routes: Record<string, unknown>, role: 'admin' | 'member' = 'admin') {
  const api = mockApi({ [`GET ${ONE}`]: data, ...routes });
  open(<OrdersPage title="Orders" />, '/o/acme/orders/o1', role);
  fireEvent.click(await screen.findByRole('button', { name: button }));
  return { api, box: await dialog() };
}
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

test('adds a payment; the page shows the changed order', async () => {
  const { api, box } = await start(order({ actions: { pay: true } }), 'Add payment', { [`POST ${ONE}/payments`]: order({ values: { status: 'paid' } }) });
  expect(within(box).getByText('₹190.00 is still to be paid.')).toBeInTheDocument();
  type(/^Amount/, '1.999', box);
  click('Add the payment', box);
  expect(await within(box).findByText('Enter an amount such as 120 or 99.50.')).toBeInTheDocument();
  type(/^Amount/, '', box);
  click('Add the payment', box);
  expect(await within(box).findByText('Fill this in.')).toBeInTheDocument();
  type(/^Amount/, '90.50', box);
  await choose('Paid by', 'Card', box);
  type('Reference', 'TX1', box);
  click('Add the payment', box);
  await gone();
  expect(api.to(`POST ${ONE}/payments`)[0]!.body).toEqual({ amount: '90.50', method: 'card', reference: 'TX1', note: '' });
  expect(screen.getAllByText('Paid').length).toBeGreaterThan(0);
  expect(screen.getByText('The payment was added.')).toBeInTheDocument();
});

test('a refund starts with all that can go back, the way it came; the server may refuse', async () => {
  const data = order({ actions: { refund: true }, refundable: 190, payments: [payment({ method: 'card' })] });
  const { api, box } = await start(data, 'Refund', { [`POST ${ONE}/refunds`]: { status: 422, body: { error: 'Some fields need another look.', fields: { amount: 'Enter an amount up to ₹190.00.' } } } });
  expect(within(box).getByRole('combobox', { name: 'Paid by' })).toHaveTextContent('Card');
  click('Write down the refund', box);
  expect(await within(box).findByText('Enter an amount up to ₹190.00.')).toBeInTheDocument();
  api.set(`POST ${ONE}/refunds`, order());
  click('Write down the refund', box);
  await gone();
  expect(screen.getByText('The refund was written down.')).toBeInTheDocument();
});

test('what was paid online goes back through the gateway', async () => {
  const data = order({ actions: { refund: true }, refundable: 190, toOriginal: 150, refunding: 20, waitsUntil: '2026-12-19T10:30:00Z', payments: [payment({ method: 'card' })], online: [tried({ amount: 150 }), tried({ id: 't2', kind: 'refund', status: 'processing', amount: 20 })] });
  const { api, box } = await start(data, 'Refund', { [`POST ${ONE}/refunds`]: order() });
  expect(screen.getByText('₹20.00 is on its way back through the gateway.')).toBeInTheDocument();
  expect(screen.getByText(/The customer is paying this order online/)).toBeInTheDocument();
  expect(screen.getByText('Payment of ₹150.00').closest('a')).toHaveAttribute('href', '/o/acme/online/t1');
  expect(screen.getByText('Refund of ₹20.00')).toBeInTheDocument();
  expect(within(box).getByText(/The gateway sends up to ₹150.00 back/)).toBeInTheDocument();
  expect(within(box).queryByLabelText('Reference')).not.toBeInTheDocument();
  click('Give it back', box);
  await gone();
  expect(api.to(`POST ${ONE}/refunds`)[0]!.body).toMatchObject({ amount: '150', method: 'original' });
  expect(screen.getByText('The refund is on its way to the gateway.')).toBeInTheDocument();
});

test('a refund without a payment record asks for cash', async () => {
  const { box } = await start(order({ actions: { refund: true }, refundable: 10 }), 'Refund', {});
  expect(within(box).getByRole('combobox', { name: 'Paid by' })).toHaveTextContent('Cash');
});

test('packs, sends with tracking, and delivers', async () => {
  const { api, box } = await start(order({ actions: { pack: true } }), 'Mark packed', { [`POST ${ONE}/status`]: order({ version: 4, actions: { ship: true } }) });
  click('Mark as packed', box);
  await gone();
  expect(api.to(`POST ${ONE}/status`)[0]!.body).toEqual({ version: 3, status: 'packed', note: '' });

  api.set(`POST ${ONE}/status`, order({ version: 5, values: { payOnDelivery: true }, actions: { deliver: true } }));
  click('Send');
  const send = await dialog();
  fireEvent.mouseDown(within(send).getByRole('combobox', { name: 'Courier' }));
  const couriers = await screen.findAllByRole('option');
  expect(couriers[0]).toHaveTextContent('Not set');
  fireEvent.click(couriers[1]!);
  type('Tracking number', 'TR1', send);
  type('Tracking link', 'https://track.example', send);
  click('Send the order', send);
  await gone();
  expect(api.to(`POST ${ONE}/status`)[1]!.body).toMatchObject({ version: 4, status: 'shipped', trackingNumber: 'TR1', trackingUrl: 'https://track.example' });

  click('Mark delivered');
  const arrived = await dialog();
  expect(within(arrived).getByText(/is to be paid on delivery/)).toBeInTheDocument();
  click('Cancel', arrived);
  await gone();
});

test('cancels with a reason, stock back and the money back', async () => {
  const { api, box } = await start(order({ actions: { cancel: true }, refundable: 190 }), 'Cancel order', { [`POST ${ONE}/cancel`]: order({ values: { status: 'cancelled' } }) });
  expect(within(box).getByRole('combobox', { name: 'Paid back by' })).toBeInTheDocument();
  click('Cancel the order', box);
  await gone();
  expect(api.to(`POST ${ONE}/cancel`)[0]!.body).toMatchObject({ version: 3, restock: true, refund: { method: 'cash' } });
});

test('a cancelled order that was paid online gives the money back where it came from', async () => {
  const { api, box } = await start(order({ actions: { cancel: true }, refundable: 190, toOriginal: 190 }), 'Cancel order', { [`POST ${ONE}/cancel`]: order() });
  click('Cancel the order', box);
  await gone();
  expect(api.to(`POST ${ONE}/cancel`)[0]!.body).toMatchObject({ refund: { method: 'original' } });
});

test('cancels without giving money back', async () => {
  const { api, box } = await start(order({ actions: { cancel: true }, refundable: 190 }), 'Cancel order', { [`POST ${ONE}/cancel`]: order() });
  fireEvent.click(within(box).getByLabelText(/^Give/));
  expect(within(box).queryByRole('combobox', { name: 'Paid back by' })).not.toBeInTheDocument();
  fireEvent.click(within(box).getByLabelText('Put the products back in stock'));
  click('Cancel the order', box);
  await gone();
  const body = api.to(`POST ${ONE}/cancel`)[0]!.body;
  expect(body).toMatchObject({ restock: false });
  expect(body).not.toHaveProperty('refund');
});

test('a member is told who gives the money back', async () => {
  const { box } = await start(order({ actions: { cancel: true }, refundable: 190 }), 'Cancel order', {}, 'member');
  expect(within(box).getByText(/Ask an owner or admin/)).toBeInTheDocument();
  expect(within(box).queryByLabelText(/^Give/)).not.toBeInTheDocument();
});

test('adds a note', async () => {
  const { api, box } = await start(order(), 'Add note', { [`POST ${ONE}/notes`]: order() });
  type(/^Note/, 'Call first', box);
  click('Add the note', box);
  await gone();
  expect(api.to(`POST ${ONE}/notes`)[0]!.body).toEqual({ note: 'Call first' });
});

test('changes the contact and adds a billing address; the server names what is wrong', async () => {
  const { api, box } = await start(order({ actions: { contact: true } }), 'Edit details', { [`POST ${ONE}/contact`]: { status: 422, body: { error: 'Look again.', fields: { 'delivery.city': 'Too long.' } } } });
  type('Email', 'nope', box);
  type('City', 'Mumbai', within(box).getByRole('group', { name: 'Delivery address' }));
  click('Billing and notes', box);
  fireEvent.click(within(box).getByLabelText('Bill to the same address'));
  type('City', 'Delhi', within(box).getByRole('group', { name: 'Billing address' }));
  click('Save', box);
  expect(await within(box).findByText('Enter a valid email address')).toBeInTheDocument();
  type('Email', 'asha@acme.com', box);
  click('Save', box);
  expect(await within(within(box).getByRole('group', { name: 'Delivery address' })).findByText('Too long.')).toBeInTheDocument();
  api.set(`POST ${ONE}/contact`, order());
  click('Save', box);
  await gone();
  expect(api.to(`POST ${ONE}/contact`)[1]!.body).toMatchObject({ version: 3, email: 'asha@acme.com', delivery: { ...home, city: 'Mumbai' }, billing: { city: 'Delhi' } });
});

test('a billing address that is there is kept, or taken away', async () => {
  const { api, box } = await start(order({ actions: { contact: true }, billing: home }), 'Edit details', { [`POST ${ONE}/contact`]: order() });
  fireEvent.click(within(box).getByLabelText('Bill to the same address'));
  click('Save', box);
  await gone();
  expect(api.to(`POST ${ONE}/contact`)[0]!.body).toMatchObject({ billing: { line1: '' } });
});

describe('a return', () => {
  const lines = [line(), line({ variant: 'v2', title: 'Glass jar', returnable: false }), line({ variant: 'v3', title: 'Soap' })];

  test('is opened for the pieces that come back', async () => {
    const { api, box } = await start(order({ actions: { return: true }, lines }), 'Open a return', { [`POST ${SHOP}/returns`]: { status: 422, body: { error: 'Look again.', fields: { 'lines.0': 'All of Soap already came back.', why: 'Choose one.' } } } });
    click('Open the return', box);
    expect(await within(box).findByText('Enter how many pieces come back.')).toBeInTheDocument();
    expect(within(box).getByLabelText('Pieces of Glass jar')).toBeDisabled();
    type('Pieces of Soap', 'x', box);
    click('Open the return', box);
    expect(await within(box).findByText('Enter a whole number.')).toBeInTheDocument();
    type('Pieces of Soap', '1', box);
    type('What the customer says', 'Too small', box);
    click('Open the return', box);
    expect(await within(box).findByText('All of Soap already came back.')).toBeInTheDocument();
    expect(api.to(`POST ${SHOP}/returns`)[0]!.body).toEqual({ order: 'o1', lines: [{ variant: 'v3', quantity: 1 }], why: null, comments: 'Too small', late: false });

    api.set(`POST ${SHOP}/returns`, returned());
    fireEvent.mouseDown(within(box).getByRole('combobox', { name: 'Reason' }));
    fireEvent.click((await screen.findAllByRole('option'))[1]!);
    click('Open the return', box);
    await waitFor(() => expect(address()).toBe('/o/acme/returns/r1'));
  });

  test('a late one warns first', async () => {
    const { box } = await start(order({ actions: { lateReturn: true } }), 'Open a late return', {});
    expect(within(box).getByText(/days for a return are over/)).toBeInTheDocument();
    click('Cancel', box);
    await gone();
  });
});

describe('store credit', () => {
  test('can pay for an order', async () => {
    const { api, box } = await start(order({ actions: { pay: true }, credit: 80 }), 'Add payment', { [`POST ${ONE}/payments`]: order() });
    expect(within(box).getByText(/The customer has ₹80.00 store credit/)).toBeInTheDocument();
    await choose('Paid by', 'Store credit', box);
    click('Add the payment', box);
    await gone();
    expect(api.to(`POST ${ONE}/payments`)[0]!.body).toMatchObject({ method: 'store-credit' });
  });

  test('what it paid goes back as credit; the rest as it came', async () => {
    const { box } = await start(order({ actions: { refund: true }, refundable: 190, refundableMoney: 100, payments: [payment({ method: 'card' }), payment({ method: 'store-credit' })] }), 'Refund', {});
    expect(within(box).getByText(/Up to ₹100.00 can go back\..*₹90.00 more was store credit/)).toBeInTheDocument();
    expect(within(box).getByRole('combobox', { name: 'Paid by' })).toHaveTextContent('Card');
  });

  test('an order paid only with it gives only credit back', async () => {
    const { box } = await start(order({ actions: { refund: true }, refundable: 190, refundableMoney: 0 }), 'Refund', {});
    expect(within(box).getByText(/Up to ₹190.00 can go back as store credit/)).toBeInTheDocument();
    expect(within(box).getByRole('combobox', { name: 'Paid by' })).toHaveTextContent('Store credit');
  });

  test('comes back by itself when an order is cancelled', async () => {
    const { box } = await start(order({ actions: { cancel: true }, refundable: 90, refundableMoney: 0, parcel: parcel({ can: { cancel: true } }) }), 'Cancel order', {});
    expect(within(box).getByText(/The courier is told to keep the parcel first/)).toBeInTheDocument();
    expect(within(box).getByText(/₹90.00 store credit goes back to the customer by itself/)).toBeInTheDocument();
    expect(within(box).queryByLabelText(/^Give/)).not.toBeInTheDocument();
  });
});

test('a test order says so, with what store credit paid', async () => {
  mockApi({ [`GET ${ONE}`]: order({ test: true, creditUsed: 40 }) });
  open(<OrdersPage title="Orders" />, '/o/acme/orders/o1');
  expect(await screen.findByText('Test order')).toBeInTheDocument();
  expect(screen.getByText('Paid with store credit')).toBeInTheDocument();
});
