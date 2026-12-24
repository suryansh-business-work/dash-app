import { fireEvent, screen, within } from '@testing-library/react';
import { click, type } from '../test/fixtures.tsx';
import { account, GET, keep, POST, visit } from './testkit.tsx';

beforeEach(() => window.localStorage.clear());

const ASK = POST('/questions');

test('a shopper asks about an order and hears where the answer comes', async () => {
  keep('contact', { name: 'Old', email: 'old@example.com', phone: '' });
  const { api } = visit('/contact?order=ORD-1', { [ASK]: { status: 422, body: { error: 'Look again.', fields: { message: 'Write your question.' } } } });
  expect(await screen.findByRole('form', { name: 'Contact us' })).toBeInTheDocument();
  expect(within(screen.getByRole('contentinfo')).getByRole('link', { name: 'Contact us' })).toHaveAttribute('href', '/p/acme/contact');
  expect(screen.getByLabelText(/^Your email/)).toHaveValue('old@example.com');
  click('Send');
  expect(await screen.findByText('Write your question.')).toBeInTheDocument();
  type(/^Your question/, 'Where is it?');
  fireEvent.change(screen.getByLabelText('Website', { selector: 'input' }), { target: { value: 'x' } });
  api.set(ASK, { ok: true });
  click('Send');
  expect(await screen.findByText('We have your question and answer it to old@example.com.')).toBeInTheDocument();
  expect(api.to(ASK).at(-1)!.body).toEqual({ name: 'Old', email: 'old@example.com', phone: '', topic: 'order', orderNumber: 'ORD-1', message: 'Where is it?', website: 'x' });
});

test('the form knows who is signed in, and starts empty for a stranger', async () => {
  const first = visit('/contact', { [GET('/account')]: { account: account() } }, { accountsOn: true });
  expect(await screen.findByLabelText(/^Your name/)).toHaveValue('Asha Rao');
  first.unmount();
  visit('/contact');
  expect(await screen.findByLabelText(/^Your email/)).toHaveValue('');
});
