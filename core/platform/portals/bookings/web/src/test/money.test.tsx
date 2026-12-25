/** Tax, the reminder to pay, and payments by UPI. */
import { fireEvent, screen, waitFor } from '@testing-library/react';
import type { Claim } from '../api.ts';
import { BookingsPage } from '../bookings/BookingsPage.tsx';
import { SettingsSection } from '../setup/SettingsPage.tsx';
import { Today } from '../Today.tsx';
import { API, booking, click, dialog, from, open, press, quote, row, settings, today, type } from './fixtures.tsx';
import { card, eventFacts, events, GET, mine, POST, prove, visit } from './visit.tsx';

const B = `${API}/bookings/b1`;
const claim = (change: Partial<Claim> = {}): Claim => ({ reference: 'UTR123456789', amount: 40, at: from(-1), status: 'waiting', by: '', note: '', ...change });

describe('tax', () => {
  it('stands at each price that does not hold it, and in the total', async () => {
    const { unmount } = visit('', { [GET('/events')]: events(card()) }, { taxExtra: '+ 18% GST' });
    expect(await screen.findByText(/^1 h · .*40.* \+ 18% GST$/)).toBeInTheDocument();
    expect(await screen.findByText(/15.* \+ 18% GST · 5 places left$/)).toBeInTheDocument();
    unmount();
    visit('/e/e1', { [GET('/events/e1')]: eventFacts(), [POST('/quote')]: quote({ total: 118, tax: 18, taxRate: 18 }) });
    await prove();
    expect(await screen.findByText(/18.* of it is tax \(18%\)\.$/)).toBeInTheDocument();
  });

  it('is shown on the booking', async () => {
    const { unmount } = visit('/my#key1', { [GET('/my')]: mine({ price: 118, tax: 18, taxName: 'GST', taxRate: 18 }) });
    expect(await screen.findByText('GST in it')).toBeInTheDocument();
    expect(screen.getByText(/18.* \(18%\)$/)).toBeInTheDocument();
    unmount();
    const paid = { id: 'y1', number: 'PAY-1', kind: 'payment' as const, amount: 118, method: 'cash', reference: '', note: '', tax: 18, at: from(-1) };
    open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: booking({ price: 118, tax: 18, taxRate: 18 }, { payments: [paid] }) });
    await press('Money', 'tab');
    expect(await screen.findByText('Tax in it')).toBeInTheDocument();
    expect(screen.getByText(/18.* tax in it/)).toBeInTheDocument();
  });
});

describe('the settings of money', () => {
  const PUT = `PUT ${API}/settings`;
  const show = () => open(SettingsSection, 'settings', { [`GET ${API}/settings`]: settings(), [PUT]: {} });

  it('hold tax, the UPI ID, the reminder and the rating', async () => {
    const { api } = show();
    await screen.findByLabelText(/^UPI ID/);
    type(/^UPI ID/, 'acme@okbank');
    type(/^Minutes until a reminder/, '20');
    type(/^Hours after a visit/, '3');
    expect(screen.queryByLabelText(/^Rate in percent/)).toBeNull();
    click('Add tax (GST) to bookings', 'switch');
    type(/^Rate in percent/, '5');
    type(/^Your tax number/, '29ABCDE1234F1Z5');
    click('Your prices include the tax already', 'switch');
    click('Save settings');
    await waitFor(() => expect(api.to(PUT)[0]?.body).toMatchObject({ upiId: 'acme@okbank', nudgeMinutes: 20, ratingHours: 3, tax: { on: true, rate: 5, included: true, number: '29ABCDE1234F1Z5' } }));
  });

  it('point at what cannot be', async () => {
    const { api } = show();
    await screen.findByLabelText(/^UPI ID/);
    type(/^UPI ID/, 'acme');
    type(/^Minutes until a reminder/, '60');
    click('Add tax (GST) to bookings', 'switch');
    type(/^Rate in percent/, '0');
    click('Save settings');
    expect(await screen.findByText('Enter a UPI ID like name@bank.')).toBeInTheDocument();
    expect(screen.getByText('Use fewer minutes than a place is kept.')).toBeInTheDocument();
    expect(screen.getByText('Enter a rate above 0, up to 100.')).toBeInTheDocument();
    expect(api.to(PUT)).toHaveLength(0);
  });
});

describe('a UPI payment, for the visitor', () => {
  const upi = { code: 'upi://pay?pa=acme@okbank&am=20.00', id: 'acme@okbank', amount: 20, waiting: null, rejected: null };
  const owing = (change = {}) => mine({ status: 'pending', owed: 20, upi, ...change });

  it('is a code to scan and a reference to give', async () => {
    const { api } = visit('/my#key1', { [GET('/my')]: owing(), [POST('/my/upi')]: owing({ upi: { ...upi, code: '', id: '', waiting: 'UTR123456789' } }) });
    expect(await screen.findByRole('img', { name: /^UPI code to pay .*20/ })).toBeInTheDocument();
    expect(screen.getByText('acme@okbank')).toBeInTheDocument();
    expect(screen.queryByText('Pay at your visit.')).toBeNull();
    expect(screen.getByRole('link', { name: 'Open a UPI app on this phone' })).toHaveAttribute('href', upi.code);
    type(/^Reference of the payment/, '12');
    click('I have paid');
    expect(await screen.findByText('It has 8 to 35 letters and digits, often 12 digits.')).toBeInTheDocument();
    type(/^Reference of the payment/, 'UTR 123456789');
    click('I have paid');
    expect(await screen.findByText(/^You told us of a UPI payment with the reference UTR123456789\./)).toBeInTheDocument();
    expect(screen.getByText('We look for your payment and answer by email. Your place is kept.')).toBeInTheDocument();
    expect(screen.queryByLabelText(/^Reference of the payment/)).toBeNull();
    expect(api.to(POST('/my/upi'))[0]!.body).toEqual({ reference: 'UTR 123456789' });
  });

  it('is asked for again when it was not found', async () => {
    visit('/my#key1', { [GET('/my')]: owing({ upi: { ...upi, rejected: { reference: 'UTR1', note: 'Ask your bank.' } } }) });
    expect(await screen.findByText(/^We did not find the payment with the reference UTR1\. Ask your bank\.$/)).toBeInTheDocument();
  });
});

describe('a UPI payment, for the team', () => {
  const told = booking({ status: 'pending' }, { claims: [claim({ reference: 'UTR000000000', status: 'rejected', by: 'Asha Rao', note: 'Not there' }), claim()] });
  const done = booking({}, { claims: [claim({ status: 'confirmed', by: 'Asha Rao' })] });

  it('waits on the page of the day', async () => {
    open(Today, 'today', { [`GET ${API}/today`]: today({ upi: [row({ upiReference: 'UTR123456789' })] }) });
    expect(await screen.findByText('UPI payments to check')).toBeInTheDocument();
    expect(screen.getByText(/UPI UTR123456789$/)).toBeInTheDocument();
  });

  it('counts only once the money was found', async () => {
    const { api } = open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: told, [`POST ${B}/upi-confirm`]: done });
    expect(await screen.findByText('UPI payment to check')).toBeInTheDocument();
    click('Money', 'tab');
    expect(await screen.findByText(/^Not found · Asha Rao · Not there/)).toBeInTheDocument();
    click('It arrived');
    const ask = await dialog();
    expect(ask.getByText(/^Look for the reference UTR123456789 in your bank account first\./)).toBeInTheDocument();
    fireEvent.change(ask.getByLabelText(/^Amount that arrived/), { target: { value: '39' } });
    fireEvent.click(ask.getByRole('button', { name: 'It arrived' }));
    expect(await screen.findByText('The payment is confirmed.')).toBeInTheDocument();
    expect(api.to(`POST ${B}/upi-confirm`)[0]!.body).toEqual({ amount: 39 });
    expect(await screen.findByText(/^It arrived · Asha Rao/)).toBeInTheDocument();
  });

  it('is refused when it is not there', async () => {
    const { api } = open(BookingsPage, 'bookings/b1', { [`GET ${B}`]: told, [`POST ${B}/upi-reject`]: booking() });
    await press('Money', 'tab');
    await press('Not found');
    const ask = await dialog();
    fireEvent.change(ask.getByLabelText('What the visitor is told'), { target: { value: 'Ask your bank.' } });
    fireEvent.click(ask.getByRole('button', { name: 'Not found' }));
    expect(await screen.findByText('The visitor is told.')).toBeInTheDocument();
    expect(api.to(`POST ${B}/upi-reject`)[0]!.body).toEqual({ note: 'Ask your bank.' });
  });
});
