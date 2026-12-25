import { mockApi, record } from '@dashapp/platform-ui/testing';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { choose, click, dialog, M, open, page, pick, SHOP, type } from '../test/fixtures.tsx';
import { shown } from '../store/testkit.tsx';
import { blank, formOf, hiddenBy, NO_ITEM, sectionOf, toLocal, type PageView, type Section } from './shape.ts';
import { ShopPage } from './ShopPage.tsx';

const upload = vi.hoisted(() => vi.fn());
vi.mock('@dashapp/platform-ui', async (original) => ({ ...(await original<object>()), uploadFile: upload }));
beforeEach(() => upload.mockReset());

const HOME = `${SHOP}/sections/home`;
const PREVIEW = `POST ${HOME}/preview`;
const view = (sections: Section[] = [], change: Partial<PageView> = {}): PageView => ({ page: 'home', version: sections.length ? 3 : 0, sections, by: 'asha@acme.com', at: sections.length ? '2026-12-19T10:00:00Z' : '', names: {}, ...change });
const words = (change: Partial<Section> = {}) => blank({ id: 's1', kind: 'text', title: 'Hello', text: 'Welcome', ...change });
/** Answers a preview with what was sent, as a text section each. */
const show = (data: PageView, routes: Record<string, unknown> = {}, role: 'admin' | 'member' = 'admin') => {
  const api = mockApi({ [`GET ${HOME}`]: data, [PREVIEW]: { sections: [shown({ id: 's1', title: 'Seen by shoppers', text: 'x' })] }, [`GET ${SHOP}/places`]: [{ link: '/deals', label: 'Deals' }], ...routes });
  return { api, ...open(<ShopPage title="First page" />, '/o/acme/shop-page', role) };
};
const gone = () => waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
const titles = () => within(screen.getByRole('list', { name: 'Sections' })).getAllByRole('listitem').map((l) => l.getAttribute('aria-label'));

test('a new page starts with the usual sections, or with nothing', async () => {
  const { api } = show(view());
  expect(await screen.findByText('Nothing is arranged here.')).toBeInTheDocument();
  click('Start with the usual sections');
  expect(titles()).toEqual(['Categories', 'Featured', 'New', 'Reduced', 'Bestsellers']);
  expect(screen.getByText('Shoppers do not see your changes yet.')).toBeInTheDocument();
  expect(await screen.findByRole('heading', { name: 'Seen by shoppers' })).toBeInTheDocument();
  click('Throw away');
  click('Cancel', await dialog());
  await gone();
  expect(titles()).toHaveLength(5);
  // The other page keeps them.
  api.set(`GET ${SHOP}/sections/deals`, view([], { page: 'deals' }));
  fireEvent.click(screen.getByRole('tab', { name: 'Deals' }));
  expect(await screen.findByText(/stand over the list of everything that is reduced/)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Start with the usual sections' })).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole('tab', { name: 'First page' }));
  await waitFor(() => expect(titles()).toHaveLength(5));
  click('Throw away');
  click('Throw them away', await dialog());
  expect(await screen.findByText('Nothing is arranged here.')).toBeInTheDocument();
});

test('sections are moved, turned off, copied and deleted, then saved together', async () => {
  const all = [words(), blank({ id: 's2', title: 'New', source: 'new', until: '2090-01-01T00:00:00Z' }), blank({ id: 's3', kind: 'banners', items: [NO_ITEM, NO_ITEM] })];
  const { api } = show(view(all), { [`PUT ${HOME}`]: { status: 409, body: { error: 'Somebody else changed the page meanwhile.' } } });
  expect(await screen.findByText(/Last changed .* by asha@acme.com/)).toBeInTheDocument();
  expect(screen.getByText(/^Products · The newest · Until /)).toBeInTheDocument();
  expect(screen.getByText('Banners · 2 in it')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Move Hello up' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Move Banners down' })).toBeDisabled();
  click('Move Hello down');
  click('Move Banners up');
  expect(titles()).toEqual(['New', 'Banners', 'Hello']);
  click('Turn off New');
  expect(screen.getByRole('button', { name: 'Turn on New' })).toBeInTheDocument();
  click('Copy Hello');
  click('Delete Banners');
  expect(titles()).toEqual(['New', 'Hello', 'Hello']);
  click('Save the page');
  expect(await screen.findByText('Somebody else changed the page meanwhile.')).toBeInTheDocument();
  api.set(`PUT ${HOME}`, view([words()], { version: 4 }));
  click('Save the page');
  expect(await screen.findByText('Shoppers see the new page.')).toBeInTheDocument();
  const sent = api.to(`PUT ${HOME}`).at(-1)!.body as { version: number; sections: Section[] };
  expect([sent.version, sent.sections.map((s) => [s.title, s.active])]).toEqual([3, [['New', false], ['Hello', true], ['Hello', true]]]);
  expect(new Set(sent.sections.map((s) => s.id)).size).toBe(3);
  await waitFor(() => expect(titles()).toEqual(['Hello']));
  expect(screen.queryByText('Shoppers do not see your changes yet.')).not.toBeInTheDocument();
  click('Delete Hello');
  api.set(`PUT ${HOME}`, view([], { version: 5 }));
  click('Save the page');
  expect(await screen.findByText('The page shows the usual again.')).toBeInTheDocument();
});

test('adds products of a collection; the server says what is missing', async () => {
  const { api } = show(view(), { [`GET ${M('collections')}`]: page([record({ name: 'Summer' }, { id: 'col1' })]), [PREVIEW]: { status: 422, body: { error: 'Look again.', fields: { 'sections.0.collection': 'Choose what it shows.' } } } });
  await screen.findByText('Nothing is arranged here.');
  click('Add a section');
  const box = await dialog();
  type('Title', 'For summer', box);
  await choose('Which products', 'A collection', box);
  click('Add it', box);
  expect(await within(box).findByText('Choose what it shows.')).toBeInTheDocument();
  api.set(PREVIEW, { sections: [] });
  await pick('Collection', 'Sum', 'Summer', box);
  type('How many products', '4', box);
  click('Layout and link', box);
  fireEvent.change(within(box).getByRole('combobox', { name: 'The title leads to' }), { target: { value: 'https://x.example/' } });
  type('From', '2090-01-01T10:00', box);
  click('Add it', box);
  await gone();
  expect(titles()).toEqual(['For summer']);
  expect(screen.getAllByText(/^From .*2090/).length).toBeGreaterThan(0);
  const sent = (api.to(PREVIEW).at(-1)!.body as { sections: Section[] }).sections[0]!;
  expect(sent).toMatchObject({ kind: 'products', source: 'collection', collection: 'col1', category: '', most: 4, link: 'https://x.example/', from: new Date('2090-01-01T10:00').toISOString(), until: null });
  // The name of what was chosen stays known.
  click('Change For summer');
  expect(within(await dialog()).getByText('Summer')).toBeInTheDocument();
});

test('every kind asks for what it needs', async () => {
  const { api } = show(view(), { [`GET ${M('categories')}`]: page([]) });
  await screen.findByText('Nothing is arranged here.');
  click('Add a section');
  const box = await dialog();
  await choose('Which products', 'A category', box);
  expect(within(box).getByRole('combobox', { name: 'Category' })).toBeInTheDocument();
  await choose('Which products', 'Products chosen by hand', box);
  expect(within(box).getByRole('combobox', { name: 'Products' })).toBeInTheDocument();
  await choose('What it shows', 'Sale', box);
  expect(within(box).getByText('The section counts down to it.')).toBeInTheDocument();
  await choose('What it shows', 'Categories', box);
  click('Layout and link', box);
  expect(within(box).getByRole('combobox', { name: 'How it stands' })).toBeInTheDocument();
  await choose('What it shows', 'Brands', box);
  expect(within(box).getByRole('combobox', { name: 'Brands' })).toBeInTheDocument();
  await choose('What it shows', 'Text', box);
  expect(within(box).getByText(/An empty line starts a paragraph/)).toBeInTheDocument();
  await choose('What it shows', 'Reasons to buy', box);
  type('Title', 'Quick', within(box).getByRole('group', { name: 'Reason 1' }));
  await choose('Drawing', 'Truck', box);
  click('Add a reason', box);
  type('Title', 'Friendly', within(box).getByRole('group', { name: 'Reason 2' }));
  // What was typed stays when the kind changes.
  await choose('What it shows', 'Slides', box);
  expect(within(box).getByRole('group', { name: 'Slide 2' })).toBeInTheDocument();
  await choose('What it shows', 'Reasons to buy', box);
  click('Add it', box);
  await gone();
  const sent = (api.to(PREVIEW).at(-1)!.body as { sections: Section[] }).sections[0]!;
  expect(sent.items.map((i) => [i.title, i.icon])).toEqual([['Quick', 'truck'], ['Friendly', 'star']]);
});

test('a picture uploads as soon as it is chosen', async () => {
  const { api } = show(view());
  await screen.findByText('Nothing is arranged here.');
  click('Add a section');
  const box = await dialog();
  await choose('What it shows', 'Banners', box);
  const field = within(within(box).getByRole('group', { name: 'Picture' })).getByLabelText('Picture', { selector: 'input' });
  const give = (...files: File[]) => fireEvent.change(field, { target: { files } });
  give();
  give(new File(['x'], 'a.txt', { type: 'text/plain' }));
  expect(within(box).getByText('Choose a picture.')).toBeInTheDocument();
  give(new File([new Uint8Array(5 * 1024 * 1024 + 1)], 'big.png', { type: 'image/png' }));
  expect(within(box).getByText('Choose a picture of at most 5 MB.')).toBeInTheDocument();
  expect(upload).not.toHaveBeenCalled();
  upload.mockRejectedValueOnce(new Error('No room left.'));
  give(new File(['x'], 'a.png', { type: 'image/png' }));
  expect(await within(box).findByText('No room left.')).toBeInTheDocument();
  upload.mockResolvedValue({ id: 'f9', name: 'a.png', mime: 'image/png', size: 1 });
  give(new File(['x'], 'a.png', { type: 'image/png' }));
  expect(await within(box).findByRole('button', { name: 'Remove: Picture' })).toBeInTheDocument();
  expect(upload.mock.calls.at(-1)![2]).toBeNull();
  expect(box.querySelector('img')).toHaveAttribute('src', `${SHOP}/pictures/f9`);
  click('Remove: Picture', box);
  expect(box.querySelector('img')).not.toBeInTheDocument();
  give(new File(['x'], 'a.png', { type: 'image/png' }));
  await within(box).findByRole('button', { name: 'Remove: Picture' });
  click('Add a banner', box);
  click('Remove Banner 2', box);
  click('Add it', box);
  await gone();
  expect((api.to(PREVIEW).at(-1)!.body as { sections: Section[] }).sections[0]!.items[0]).toEqual({ ...NO_ITEM, picture: 'f9' });
});

test('the preview says what shoppers do not see, and why it cannot be shown', async () => {
  const all = [words({ active: false }), blank({ id: 's2', title: 'Odds' }), blank({ id: 's3', kind: 'slider', items: [{ ...NO_ITEM, title: 'A', picture: 'f1' }] })];
  const { api, unmount } = show(view(all), { [PREVIEW]: { sections: [shown({ id: 's1', title: 'Hello there' }), shown({ id: 's2', kind: 'products', products: [], empty: true }), shown({ id: 's3', kind: 'slider', items: all[2]!.items }), shown({ id: 'gone', title: 'Older' })] } });
  expect(await screen.findByText('Not seen by shoppers: turned off')).toBeInTheDocument();
  expect(screen.getByText('Not seen by shoppers: nothing to show')).toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'Preview' }).querySelector('img')).toHaveAttribute('src', `${SHOP}/pictures/f1`);
  api.set(PREVIEW, { status: 422, body: { error: 'A page has at most 30 sections.' } });
  click('Turn on Hello');
  expect(await screen.findByText('A page has at most 30 sections.')).toBeInTheDocument();
  // An answer that comes after the page was left is nobody's.
  let answer = (_: unknown) => {};
  const asked = api.to(PREVIEW).length;
  api.set(PREVIEW, () => new Promise((done) => { answer = done; }));
  click('Turn off Hello');
  await waitFor(() => expect(api.to(PREVIEW).length).toBeGreaterThan(asked));
  unmount();
  await act(async () => { answer({ status: 500, body: { error: 'Too late.' } }); await new Promise((done) => { setTimeout(done, 0); }); });
  expect(screen.queryByText('Too late.')).not.toBeInTheDocument();
});

test('a member sees the page, and one that does not load can be tried again', async () => {
  const { unmount } = show(view([words()]), {}, 'member');
  expect(await screen.findByRole('listitem', { name: 'Hello' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Change|Add|Save/ })).not.toBeInTheDocument();
  unmount();
  const { api } = show(view(), { [`GET ${HOME}`]: { status: 500, body: { error: 'Broken.' } } });
  expect(await screen.findByText('Broken.')).toBeInTheDocument();
  api.set(`GET ${HOME}`, view());
  click('Try again');
  expect(await screen.findByText('Nothing is arranged here.')).toBeInTheDocument();
});

test('what a form holds becomes the section again', () => {
  const now = Date.parse('2026-12-24T12:00:00Z');
  expect(hiddenBy({ active: true, from: null, until: null }, now)).toBeNull();
  expect(hiddenBy({ active: true, from: null, until: '2026-12-24T11:00:00Z' }, now)).toMatch(/^Ended /);
  expect(toLocal(null)).toBe('');
  const chosen = blank({ id: 's1', source: 'chosen', products: ['p1', 'p2'], until: '2026-12-24T12:00:00.000Z' });
  const form = formOf(chosen, { p1: 'Cup' });
  expect(form.products).toEqual([{ id: 'p1', name: 'Cup' }, { id: 'p2', name: 'Deleted' }]);
  expect(sectionOf('s1', form)).toEqual(chosen);
  const slides = blank({ id: 's1', kind: 'slider', items: [{ ...NO_ITEM, title: 'One' }] });
  expect(sectionOf('s1', formOf(slides, {}))).toEqual(slides);
  const brands = blank({ id: 's1', kind: 'brands', groups: ['b1'] });
  expect(sectionOf('s1', formOf(brands, {}))).toEqual(brands);
  const category = blank({ id: 's1', source: 'category', category: 'c1' });
  expect(sectionOf('s1', formOf(category, {}))).toEqual(category);
});
