import { mockApi } from '@dashapp/platform-ui/testing';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { ComponentsAnswer, ScreenPart } from './api.ts';
import { API, show, window2 } from './fixtures.ts';
import { ComponentHeatmap } from './ComponentHeatmap.tsx';

const URL = `${API}/components`;
const part = (over: Partial<ScreenPart> = {}): ScreenPart => ({ name: 'banner', views: 40, clicks: 4, clickRate: 10, seenShare: 80, averageExposureMs: 2400, box: { x: 10, y: 5, w: 40, h: 10 }, ignored: false, ...over });
const answer = (over: Partial<ComponentsAnswer> = {}): ComponentsAnswer => ({
  window: window2, screens: ['/shop', '/cart'], screen: '/shop', picture: null, pageViews: 50, pageRatio: 3, minViews: 20,
  parts: [part(), part({ name: 'footer-link', clicks: 0, clickRate: 0, averageExposureMs: 600, ignored: true, box: { x: 10, y: 90, w: 30, h: 4 } }), part({ name: 'newsletter', box: null, seenShare: null, clickRate: null, averageExposureMs: null })],
  ...over,
});
const page = () => show(<ComponentHeatmap title="Component heatmap" />);

describe('ComponentHeatmap', () => {
  it('shows which named parts are seen and used, each figure in writing', async () => {
    const api = mockApi({ [`GET ${URL}`]: answer() });
    page();
    expect(await screen.findByRole('img', { name: /where its named parts lie/ })).toBeInTheDocument();
    expect(screen.getByTitle('banner: 40 views, 4 clicks, 2.4 s in view')).toBeInTheDocument();
    // The part with no place is only in the table.
    expect(screen.queryByTitle(/newsletter:/)).not.toBeInTheDocument();
    const table = await screen.findByRole('table', { name: 'Named parts of /shop' });
    expect(within(table).getByRole('row', { name: /footer-link 40 80% 0 0% 0\.6 s Seen but not used/ })).toBeInTheDocument();
    expect(within(table).getByRole('row', { name: /newsletter 40 — 4 — — —/ })).toBeInTheDocument();
    expect(screen.getByText('1')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Add a picture of this page' })).toHaveAttribute('href', '/o/acme/screen-pictures');
    await userEvent.click(await screen.findByRole('combobox', { name: 'Page or screen' }));
    await userEvent.click(await screen.findByRole('option', { name: '/cart' }));
    await waitFor(() => expect(api.calls.at(-1)!.query.get('screen')).toBe('/cart'));
  });

  it('shades by what is asked, over the picture of the page', async () => {
    const picture = { id: 'f1', url: '/api/o/acme/files/f1', platform: 'any', record: 'r1' };
    mockApi({ [`GET ${URL}`]: answer({ picture, pageRatio: null, parts: [...answer().parts, part({ name: 'sidebar', averageExposureMs: null, clickRate: null })] }) });
    const { container } = page();
    expect(await screen.findByRole('link', { name: 'Change the pictures' })).toBeInTheDocument();
    const image = container.querySelector<HTMLImageElement>('img[src="/api/o/acme/files/f1"]')!;
    // A picture that has not said its size yet leaves the page in its usual shape.
    image.dispatchEvent(new Event('load'));
    Object.defineProperty(image, 'naturalWidth', { value: 400 });
    Object.defineProperty(image, 'naturalHeight', { value: 800 });
    image.dispatchEvent(new Event('load'));
    for (const metric of ['Clicks per view', 'Seen but not used', 'Time in view']) {
      await userEvent.click(screen.getByRole('combobox', { name: 'Shade by' }));
      await userEvent.click(await screen.findByRole('option', { name: metric }));
    }
    expect(screen.getByTitle(/footer-link: 40 views/)).toBeInTheDocument();
  });

  it('says what is missing', async () => {
    const api = mockApi({ [`GET ${URL}`]: answer({ screens: [], screen: '', parts: [] }) });
    const { unmount } = page();
    expect(await screen.findByText(/No named part was seen in this period/)).toBeInTheDocument();
    unmount();
    api.set(`GET ${URL}`, answer({ screen: '/shop', parts: [] }));
    const again = page();
    expect(await screen.findByText(/No named part of this page was seen in this period/)).toBeInTheDocument();
    again.unmount();
    // Parts that have no place are listed without a picture of the page.
    api.set(`GET ${URL}`, answer({ parts: [part({ box: null })] }));
    const third = page();
    expect(await screen.findByRole('table', { name: 'Named parts of /shop' })).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: /where its named parts lie/ })).not.toBeInTheDocument();
    third.unmount();
    api.set(`GET ${URL}`, answer({ parts: [part({ clicks: 0, clickRate: null, averageExposureMs: null })] }));
    page();
    // Nothing to shade by: the part is drawn, but faintly.
    expect(await screen.findByTitle(/banner: 40 views, 0 clicks, — in view/)).toBeInTheDocument();
  });
});
