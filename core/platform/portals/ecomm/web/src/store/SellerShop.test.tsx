import { fireEvent, screen, within, waitFor } from '@testing-library/react';
import { card, GET, here, item, visit } from './testkit.tsx';
import type { SellerPage } from './api.ts';

beforeEach(() => window.localStorage.clear());

const zed = (change: Partial<SellerPage> = {}): SellerPage => ({
  name: 'Zed Ceramics', slug: 'zed-ceramics', logo: 'https://zed.example/logo.png', about: 'Plates and mugs made by hand.', website: 'https://zed.example', since: '2026-12-01',
  rating: 4.5, reviewCount: 2, products: [card({ name: 'Blue Mug', slug: 'blue-mug' })], ...change,
});
const reviews = { items: [], stars: {}, total: 0, pages: 0 };

test('a product says who sells it, and the seller has a page', async () => {
  visit('/item/mug', { [GET('/products/mug')]: item({ seller: { name: 'Zed Ceramics', slug: 'zed-ceramics' } }), [GET('/products/mug/reviews')]: reviews, [GET('/sellers/zed-ceramics')]: zed() });
  fireEvent.click(await screen.findByRole('link', { name: 'Zed Ceramics' }));
  expect(here()).toBe('/sellers/zed-ceramics');
  expect(await screen.findByRole('heading', { name: 'Zed Ceramics' })).toBeInTheDocument();
  expect(screen.getByRole('img', { name: 'Logo of Zed Ceramics' })).toBeInTheDocument();
  expect(screen.getByText('Plates and mugs made by hand.')).toBeInTheDocument();
  expect(screen.getByText('Selling here since 2026-12-01')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'https://zed.example' })).toBeInTheDocument();
  expect(within(screen.getByRole('list', { name: 'Products of Zed Ceramics' })).getByText('Blue Mug')).toBeInTheDocument();
  await waitFor(() => expect(document.title).toBe('Zed Ceramics | Acme Store'));
});

test('a seller with nothing on sale, no logo and no words, and one that is gone', async () => {
  const { unmount } = visit('/sellers/tom', { [GET('/sellers/tom')]: zed({ name: 'Tom Tools', slug: 'tom', logo: null, about: '', website: null, products: [], rating: null, reviewCount: 0 }) });
  expect(await screen.findByText('Nothing of this seller is on sale now.')).toBeInTheDocument();
  expect(screen.queryByRole('img')).not.toBeInTheDocument();
  unmount();
  visit('/sellers/gone', { [GET('/sellers/gone')]: { status: 404, body: { error: 'There is no such seller.' } } });
  expect(await screen.findByText('There is no such seller.')).toBeInTheDocument();
});
