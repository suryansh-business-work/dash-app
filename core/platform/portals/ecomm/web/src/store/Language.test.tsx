import { fireEvent, screen, waitFor } from '@testing-library/react';
import { click } from '../test/fixtures.tsx';
import { card, GET, item, keep, kept, listing, visit } from './testkit.tsx';

const LANGUAGES = [
  { code: 'en', name: 'English', nativeName: 'English', rtl: false }, { code: 'hi', name: 'Hindi', nativeName: 'हिन्दी', rtl: false },
  { code: 'ar', name: 'Arabic', nativeName: 'العربية', rtl: true },
];
const HINDI = { texts: { 'Add to cart': 'कार्ट में डालें', 'Sold by {{it}}': '{{it}} बेचता है', '{{count}} product': '{{count}} उत्पाद', '{{count}} products': { one: '{{count}} उत्पाद', other: '{{count}} उत्पाद' } } };
const routes = {
  [GET('/texts/en')]: { texts: {} }, [GET('/texts/hi')]: HINDI, [GET('/texts/ar')]: { texts: { 'Add to cart': 'أضف إلى السلة' } },
  [GET('/products')]: listing({ items: [card()], total: 4 }), [GET('/products/mug')]: item({ seller: { slug: 'asha', name: 'Asha' } }),
  [GET('/products/mug/reviews')]: { items: [], stars: {}, total: 0, pages: 1 },
};
const page = () => document.documentElement;

beforeEach(() => window.localStorage.clear());
afterEach(() => vi.restoreAllMocks());

test('a shop without languages asks for no texts and offers none', async () => {
  const { api } = visit('/item/mug', routes);
  expect(await screen.findByRole('button', { name: 'Add to cart' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Language' })).not.toBeInTheDocument();
  expect(api.to(GET('/texts/en'))).toHaveLength(0);
  expect(page().lang).toBe('en');
});

test('the shopper picks a language, which this browser keeps', async () => {
  const { unmount } = visit('/item/mug', routes, { languages: LANGUAGES });
  click('Language', (await screen.findByRole('button', { name: 'Add to cart' })).ownerDocument.body);
  expect(screen.getByRole('menuitem', { name: 'English' })).toHaveClass('Mui-selected');
  fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
  await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
  click('Language');
  fireEvent.click(screen.getByRole('menuitem', { name: 'हिन्दी' }));
  expect(await screen.findByRole('button', { name: 'कार्ट में डालें' })).toBeInTheDocument();
  expect(screen.getByText('बेचता है', { exact: false })).toHaveTextContent('Asha बेचता है');
  expect(kept('language')).toBe('hi');
  expect([page().lang, page().dir]).toEqual(['hi', 'ltr']);
  fireEvent.click(screen.getByRole('button', { name: 'Language' }));
  fireEvent.click(screen.getByRole('menuitem', { name: 'العربية' }));
  expect(await screen.findByRole('button', { name: 'أضف إلى السلة' })).toBeInTheDocument();
  expect([page().lang, page().dir]).toEqual(['ar', 'rtl']);
  unmount();
  expect([page().lang, page().dir]).toEqual(['en', 'ltr']);
});

test('starts in the language of the browser when the shop has it, else in its own', async () => {
  vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['hi-IN', 'en']);
  const first = visit('/shop', routes, { languages: LANGUAGES });
  expect(await screen.findByText('4 उत्पाद')).toBeInTheDocument();
  first.unmount();
  vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['fr-FR']);
  // Only one language: nothing to pick.
  const second = visit('/shop', routes, { languages: [LANGUAGES[1]!], language: 'hi' });
  expect(await screen.findByText('4 उत्पाद')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Language' })).not.toBeInTheDocument();
  second.unmount();
});

test('reads in English when the texts cannot be loaded', async () => {
  keep('language', 'hi');
  visit('/shop', { ...routes, [GET('/texts/hi')]: { status: 500, body: { error: 'Broken.' } } }, { languages: LANGUAGES });
  expect(await screen.findByText('4 products')).toBeInTheDocument();
  expect(page().lang).toBe('en');
});
