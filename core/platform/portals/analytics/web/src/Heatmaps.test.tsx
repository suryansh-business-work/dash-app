import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { Heat, HeatmapAnswer } from './api.ts';
import { API, savedFiles, show, window2 } from './fixtures.ts';
import { Heatmaps } from './Heatmaps.tsx';

const shots = vi.hoisted(() => ({ domToBlob: vi.fn() }));
vi.mock('modern-screenshot', () => ({ domToBlob: shots.domToBlob }));

const URL = `${API}/heatmap`;
const heat = (over: Partial<Heat> = {}): Heat => ({
  clicks: 10, visits: 4, averageDepth: 62.5,
  cells: [{ row: 0, column: 4, clicks: 8, share: 80, element: 'Buy' }, { row: 19, column: 9, clicks: 2, share: 20, element: '' }],
  reach: [{ depth: 10, visits: 4, share: 100 }, { depth: 20, visits: 2, share: 50 }], ...over,
});
const nothing = heat({ clicks: 0, visits: 0, averageDepth: null, cells: [], reach: [] });
const answer = (over: Partial<HeatmapAnswer> = {}): HeatmapAnswer => ({ window: window2, screens: ['/shop', '/cart'], screen: '/shop', picture: null, columns: 10, rows: 20, heat: heat(), compared: null, difference: null, ...over });
const choose = async (field: string, option: string) => {
  await userEvent.click(await screen.findByRole('combobox', { name: field }));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};
const page = () => show(<Heatmaps title="Heatmaps" />);

describe('Heatmaps', () => {
  it('shows where a page is clicked and how far it is read, each figure in writing', async () => {
    const api = mockApi({ [`GET ${URL}`]: answer() });
    page();
    expect(await screen.findByText('10 clicks. Most are in row 1, column 5, on “Buy”: 80%.')).toBeInTheDocument();
    expect(screen.getByTitle('Row 20, column 10: 2 clicks (20%)')).toHaveTextContent('2');
    expect(await screen.findByRole('row', { name: /Row 20, column 10 — 2 20%/ })).toBeInTheDocument();
    expect(within(screen.getByRole('table', { name: 'How far people scroll' })).getByRole('row', { name: /20% of the page 50% \(2\)/ })).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    await choose('Page or screen', '/cart');
    await waitFor(() => expect(api.calls.at(-1)!.query.get('screen')).toBe('/cart'));
  });

  it('is saved as an image that says which page and days it is of', async () => {
    shots.domToBlob.mockResolvedValue(new Blob(['png']));
    const files = savedFiles();
    mockApi({ [`GET ${URL}`]: answer() });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Save as an image: Clicks' }));
    await waitFor(() => expect(files).toHaveLength(1));
    const drawn = shots.domToBlob.mock.calls[0]![0] as HTMLElement;
    expect(drawn).toHaveTextContent(/^\/shop · .*2026 – .*2026/);
    expect(drawn).toHaveTextContent('8');
  });

  it('lays the period before beside it, with the difference in points', async () => {
    const before = heat({ clicks: 5, averageDepth: 40, cells: [{ row: 0, column: 4, clicks: 5, share: 100, element: '' }], reach: [{ depth: 10, visits: 1, share: 100 }] });
    const api = mockApi({ [`GET ${URL}`]: answer({ compared: before, difference: [{ row: 0, column: 4, points: -20 }, { row: 19, column: 9, points: 20 }] }) });
    page();
    await choose('Compare with', 'The period before');
    await waitFor(() => expect(api.calls.at(-1)!.query.get('by')).toBe('before'));
    expect(await screen.findByText('The period before: 5')).toBeInTheDocument();
    expect(screen.getByText('5 clicks. Most are in row 1, column 5: 100%.')).toBeInTheDocument();
    expect(screen.getByTitle('Row 1, column 5: −20 points')).toHaveTextContent('−20');
    expect(screen.getByTitle('Row 20, column 10: +20 points')).toHaveTextContent('+20');
    expect(screen.getByRole('row', { name: /20% of the page 50% \(2\) —/ })).toBeInTheDocument();
  });

  it('compares with a platform, and with a version once it is written', async () => {
    const api = mockApi({ [`GET ${URL}`]: answer({ compared: nothing, difference: [] }) });
    page();
    await choose('Compare with', 'A platform');
    await choose('Other platform', 'iOS');
    await waitFor(() => expect(api.calls.at(-1)!.query.get('against')).toBe('ios'));
    expect(await screen.findByText('Both sides are clicked in the same places.')).toBeInTheDocument();
    await choose('Compare with', 'An app version');
    await waitFor(() => expect(api.calls.at(-1)!.query.get('by')).toBe(''));
    await userEvent.type(screen.getByLabelText('Other app version'), '2.1.0');
    await waitFor(() => expect(api.calls.at(-1)!.query.get('against')).toBe('2.1.0'));
    expect(await screen.findByText('Version 2.1.0: 0')).toBeInTheDocument();
  });

  it('lays the grid over the picture of the page and takes its shape', async () => {
    const picture = { id: 'f1', url: '/api/o/acme/files/f1', platform: 'any', record: 'r1' };
    mockApi({ [`GET ${URL}`]: answer({ picture, compared: heat(), difference: [] }) });
    const { container } = page();
    expect(await screen.findByText(/Behind the heatmap: the picture kept for this page/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Change the pictures' })).toHaveAttribute('href', '/o/acme/screen-pictures');
    const pictures = await waitFor(() => {
      const found = container.querySelectorAll<HTMLImageElement>('img[src="/api/o/acme/files/f1"]');
      expect(found.length).toBeGreaterThan(0);
      return found;
    });
    // Before the picture is known the parts keep their height; once it is, they take its shape.
    const grid = screen.getAllByRole('img', { name: /where the page is clicked/ })[0]!;
    expect(grid).toHaveStyle({ gridTemplateRows: '' });
    // A picture that has not said its size yet changes nothing.
    pictures[0]!.dispatchEvent(new Event('load'));
    expect(grid).toHaveStyle({ gridTemplateRows: '' });
    Object.defineProperty(pictures[0], 'naturalWidth', { value: 400 });
    Object.defineProperty(pictures[0], 'naturalHeight', { value: 1600 });
    pictures[0]!.dispatchEvent(new Event('load'));
    await waitFor(() => expect(screen.getAllByRole('img', { name: /where the page is clicked/ })[0]).toHaveStyle({ gridTemplateRows: 'repeat(20, minmax(0, 1fr))' }));
    expect(container.querySelectorAll('img[src="/api/o/acme/files/f1"]').length).toBe(pictures.length);
  });

  it('asks for a picture when the page has none', async () => {
    mockApi({ [`GET ${URL}`]: answer() });
    page();
    expect(await screen.findByText(/The heatmap has no picture of the page behind it/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Add a picture of this page' })).toHaveAttribute('href', '/o/acme/screen-pictures');
  });

  it('says what is missing', async () => {
    const api = mockApi({ [`GET ${URL}`]: answer({ screens: [], screen: '' }) });
    const { unmount } = page();
    expect(await screen.findByText(/No page was opened in this period/)).toBeInTheDocument();
    unmount();
    api.set(`GET ${URL}`, answer({ heat: nothing }));
    page();
    expect(await screen.findByText(/No clicks with a place here/)).toBeInTheDocument();
    expect(screen.getByText(/Nothing is known about scrolling here/)).toBeInTheDocument();
  });
});
