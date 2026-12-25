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
  fireEvent.change(within(screen.getByRole('main')).getByLabelText('Website', { selector: 'input' }), { target: { value: 'x' } });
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

test('a shopper signs up for the newsletter at the foot of the page', async () => {
  const JOIN = POST('/newsletter');
  const { api } = visit('/contact', { [JOIN]: { status: 422, body: { error: 'Look again.', fields: { email: 'Enter a full email address.' } } } });
  await screen.findByRole('form', { name: 'Contact us' });
  click('Sign up');
  expect(await screen.findByText('Enter a full email address.')).toBeInTheDocument();
  api.set(JOIN, { status: 503, body: { error: 'Try again later.' } });
  type('Our news by email', 'asha@example.com');
  click('Sign up');
  expect(await screen.findByText('Try again later.')).toBeInTheDocument();
  api.set(JOIN, { ok: true });
  fireEvent.change(within(screen.getByRole('form', { name: 'Newsletter' })).getByLabelText('Website', { selector: 'input' }), { target: { value: 'x' } });
  click('Sign up');
  expect(await screen.findByText('You are signed up.')).toBeInTheDocument();
  expect(api.to(JOIN).at(-1)!.body).toEqual({ email: 'asha@example.com', website: 'x' });
});
