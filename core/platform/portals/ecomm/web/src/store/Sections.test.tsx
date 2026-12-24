import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { click } from '../test/fixtures.tsx';
import type { ShownItem, ShownSection } from './api.ts';
import { leftOf } from './Sections.tsx';
import { BASE, card, GET, here, shown, visit } from './testkit.tsx';

beforeEach(() => window.localStorage.clear());
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const part = (change: Partial<ShownItem> = {}): ShownItem => ({ eyebrow: '', title: '', text: '', picture: null, phonePicture: null, icon: '', button: '', link: '', ...change });
const home = async (sections: ShownSection[]) => {
  const page = visit('', { [GET('/home')]: { rows: [], sections } });
  await screen.findByRole('heading', { name: 'Acme Store', level: 1 });
  return page;
};
const region = (name: string) => screen.getByRole('region', { name });

test('slides go on by themselves until somebody stops them', async () => {
  await home([shown({
    kind: 'slider', title: 'News', items: [
      part({ eyebrow: 'Only now', title: 'Winter sale', text: 'Warm things', picture: 'f1', phonePicture: 'f2', link: '/deals', button: 'To the sale' }),
      part({ title: 'New mugs', link: 'https://x.example/mugs' }), part({ picture: 'f3' }),
    ],
  })]);
  const news = region('News');
  expect(within(news).getByRole('link', { name: 'To the sale' })).toHaveAttribute('href', '/p/acme/deals');
  expect(news.querySelector('img')).toHaveAttribute('src', `${BASE}/images/f1`);
  expect(news.querySelector('source')).toHaveAttribute('srcset', `${BASE}/images/f2`);
  click('Next slide', news);
  expect(within(news).getByRole('link', { name: 'Have a look' })).toHaveAttribute('href', 'https://x.example/mugs');
  expect(within(news).getByRole('link', { name: 'Have a look' })).toHaveAttribute('target', '_blank');
  click('Slide before', news);
  click('Slide before', news);
  expect(within(news).getByRole('group', { name: '3 of 3' })).toBeInTheDocument();
  expect(within(news).queryByRole('heading')).not.toBeInTheDocument();
  vi.useFakeTimers();
  click('Play the slides', news);
  act(() => { vi.advanceTimersByTime(6100); });
  expect(within(news).getByRole('group', { name: '1 of 3' })).toBeInTheDocument();
  click('Stop the slides', news);
  act(() => { vi.advanceTimersByTime(20_000); });
  expect(within(news).getByRole('group', { name: '1 of 3' })).toBeInTheDocument();
});

test('slides stay still for people who asked for less movement, and one slide has no buttons', async () => {
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('reduce'), addEventListener: vi.fn(), removeEventListener: vi.fn(), addListener: vi.fn(), removeListener: vi.fn() }));
  await home([shown({ kind: 'slider', items: [part({ title: 'One' }), part({ title: 'Two' })] }), shown({ id: 's2', kind: 'slider', title: 'Alone', items: [part({ title: 'Only' })] })]);
  expect(within(region('News of the shop')).getByRole('button', { name: 'Play the slides' })).toBeInTheDocument();
  expect(within(region('Alone')).queryByRole('button')).not.toBeInTheDocument();
});

test('banners, reasons to buy and text', async () => {
  await home([
    shown({ kind: 'banners', title: 'This week', text: 'Only now', items: [part({ eyebrow: 'New', title: 'Cups', text: 'From clay', picture: 'f1', link: '/shop?category=cups' }), part({ picture: 'f2', link: '/deals', button: 'Deals' }), part({ picture: 'f3', link: '/shop' }), part({ title: 'No link' })] }),
    shown({ id: 's2', kind: 'banners', look: 'row', items: [part({ title: 'Row', link: '/deals', button: 'Go' })] }),
    shown({ id: 's3', kind: 'points', items: [part({ icon: 'truck', title: 'Quick', text: 'Two days' }), part({ icon: 'odd', title: 'Friendly', link: '/pages/about' })] }),
    shown({ id: 's4', kind: 'text', title: 'About us', text: '# Since 1990\nBy hand', link: '/pages/about', button: 'Read more' }),
  ]);
  const offers = screen.getByRole('list', { name: 'This week' });
  expect(within(offers).getAllByRole('link').map((a) => [a.getAttribute('aria-label'), a.getAttribute('href')])).toEqual([['Cups', '/p/acme/shop?category=cups'], ['Deals', '/p/acme/deals'], ['Have a look', '/p/acme/shop']]);
  expect(within(screen.getByRole('list', { name: 'Offers' })).getByRole('link', { name: 'Row' })).toHaveTextContent('Go');
  expect(screen.getByRole('link', { name: 'Friendly' })).toHaveAttribute('href', '/p/acme/pages/about');
  expect(screen.getByRole('heading', { name: 'Quick' })).toBeInTheDocument();
  expect(screen.getByRole('heading', { name: 'Since 1990' })).toBeInTheDocument();
  fireEvent.click(screen.getByRole('link', { name: 'Read more of About us' }));
  expect(here()).toBe('/pages/about');
});

test('products, categories, brands and free delivery', async () => {
  const groups = [{ slug: 'cups', name: 'Cups', image: 'f1' }, { slug: 'a b', name: 'Odd', image: null }];
  await home([
    shown({ kind: 'products', title: 'Loved', products: [card()], more: { sort: 'popular' } }),
    shown({ id: 's2', kind: 'products', products: [card({ name: 'Cup' })], more: null }),
    shown({ id: 's3', kind: 'products', title: 'Cheaper', products: [card()], more: { sale: '1' } }),
    shown({ id: 's4', kind: 'categories', groups }), shown({ id: 's5', kind: 'brands', look: 'row', title: 'Makers', groups }),
    shown({ id: 's6', kind: 'delivery', amount: 50, everywhere: false, link: '/pages/delivery' }),
    shown({ id: 's7', kind: 'delivery', title: 'Good news', text: 'All year.', amount: 0, everywhere: true, link: '/shop', button: 'Shop now' }),
    shown({ id: 's8', kind: 'brands', groups }), shown({ id: 's9', kind: 'categories', title: 'Rooms', groups }),
  ]);
  expect(screen.getByRole('link', { name: 'See all of Loved' })).toHaveAttribute('href', '/p/acme/shop?sort=popular');
  expect(screen.getByRole('link', { name: 'See all of Cheaper' })).toHaveAttribute('href', '/p/acme/deals');
  expect(within(screen.getByRole('list', { name: 'Products' })).getByRole('link', { name: 'Cup' })).toBeInTheDocument();
  expect(within(screen.getByRole('list', { name: 'Categories' })).getByRole('link', { name: 'Odd' })).toHaveAttribute('href', '/p/acme/shop?category=a+b');
  expect(within(screen.getByRole('list', { name: 'Makers' })).getByRole('link', { name: 'Cups' })).toHaveAttribute('href', '/p/acme/shop?brand=cups');
  for (const name of ['Brands', 'Rooms']) expect(screen.getByRole('list', { name })).toBeInTheDocument();
  expect(screen.getByText('Delivery is free from €50.00.').closest('[role="alert"]')).toHaveTextContent('It depends on where it goes. More');
  expect(screen.getByText('Good news.').closest('[role="alert"]')).toHaveTextContent('Good news. Delivery is free. All year. Shop now');
});

test('a sale has steps and the time that is left', async () => {
  const tabs = [{ off: 0, products: [card(), card({ id: 'p2', name: 'Cup' })] }, { off: 20, products: [card({ id: 'p2', name: 'Cup' })] }];
  await home([
    shown({ kind: 'sale', title: 'Winter sale', tabs, until: new Date(Date.now() + 90_000_000).toISOString() }),
    shown({ id: 's3', kind: 'sale', title: 'Only large ones', tabs: [tabs[1]!] }),
    shown({ id: 's2', kind: 'sale', tabs: [tabs[0]!], until: null, link: '/shop?sale=1', button: 'All of it' }),
  ]);
  const sale = region('Winter sale');
  expect(within(region('Only large ones')).getByRole('link', { name: 'Cup' })).toBeInTheDocument();
  expect(within(sale).getByRole('timer')).toHaveTextContent(/^Ends in 1 day 0[01]:\d\d:\d\d$/);
  const first = within(sale).getByRole('timer').textContent!;
  await waitFor(() => expect(within(sale).getByRole('timer')).not.toHaveTextContent(first), { timeout: 3000 });
  expect(within(sale).getByRole('link', { name: 'See all of Winter sale' })).toHaveAttribute('href', '/p/acme/deals');
  fireEvent.click(within(sale).getByRole('tab', { name: '20% off or more' }));
  await waitFor(() => expect(within(sale).queryByRole('link', { name: 'Mug' })).not.toBeInTheDocument());
  expect(within(region('Deals')).queryByRole('tab')).not.toBeInTheDocument();
  expect(within(region('Deals')).queryByRole('timer')).not.toBeInTheDocument();
  expect(within(region('Deals')).getByRole('link', { name: 'All of it' })).toBeInTheDocument();
});

test('counts down to the end, and says when it is over', async () => {
  const now = Date.parse('2026-12-24T00:00:00Z');
  expect(leftOf('2026-12-26T01:02:03Z', now)).toBe('2 days 01:02:03');
  expect(leftOf('2026-12-24T00:00:09Z', now)).toBe('00:00:09');
  expect(leftOf('2026-12-24T00:00:00Z', now)).toBeNull();
  await home([shown({ kind: 'sale', tabs: [{ off: 0, products: [card()] }], until: new Date(Date.now() + 1200).toISOString() })]);
  expect(await screen.findByText('This has ended.', {}, { timeout: 10_000 })).toBeInTheDocument();
});

test('sections stand over the deals, also when nothing is reduced', async () => {
  const sections = [shown({ kind: 'text', title: 'Come back on Friday', text: 'Then it starts.' })];
  const { unmount } = visit('/deals', { [GET('/deals')]: { tabs: [], sections } });
  expect(await screen.findByRole('heading', { name: 'Come back on Friday' })).toBeInTheDocument();
  expect(screen.getByText('Nothing is reduced at the moment.')).toBeInTheDocument();
  unmount();
  visit('/deals', { [GET('/deals')]: { tabs: [{ off: 0, count: 1 }], sections }, [GET('/products')]: { items: [card()], total: 1, page: 1, pages: 1 } });
  expect(await screen.findByRole('heading', { name: 'Come back on Friday' })).toBeInTheDocument();
  expect(await screen.findByText('1 product')).toBeInTheDocument();
});
