import { mockApi, record, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Banners, layout, toFree } from './Banners.tsx';
import { API, definition, member } from './fixtures.ts';

const page = (items: unknown[]) => ({ items, total: items.length, page: 1, pageSize: 100 });
const picture = (id: string, name: string) => record({ name, kind: 'logo', file: { id: `f-${id}`, name: `${id}.png`, mime: 'image/png', size: 2000 } }, { id });
const library = [picture('m1', 'Brand logo'), picture('m2', 'Partner logo'), picture('m3', 'Sponsor logo'), picture('m4', 'Sale sticker')];
const none = { button: false, photo: false, logo: false };

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
});

describe('banner layout of text, logos, stickers and parts placed by hand', () => {
  it('puts the text at the top, in the middle or at the bottom, above the button', () => {
    const at = (textAt: 'top' | 'middle' | 'bottom', more = {}) => layout('portrait', 'Sale', { ...none, button: true, textAt, ...more }).headline.y;
    expect(at('top')).toBeLessThan(at('middle'));
    expect(at('middle')).toBeLessThan(at('bottom'));
    const bottom = layout('portrait', 'Sale', { ...none, button: true, textAt: 'bottom' });
    expect(bottom.headline.y + bottom.headline.size * 1.15).toBeLessThanOrEqual(bottom.button!.y);
    // A photo on top and a button below leave only the room between them.
    expect(layout('story', 'Sale', { button: true, photo: true, logo: false, textAt: 'middle' }).headline.y).toBeGreaterThan(960);
    expect(layout('portrait', 'Sale', { ...none, textAt: 'bottom' }).headline.y).toBeGreaterThan(900);
  });

  it('lines up to three logos from the edge and puts a sticker in the corner', () => {
    const all = layout('portrait', 'Sale', { ...none, logo: true, logo2: true, logo3: true, sticker: true });
    expect(all.logos.every(Boolean)).toBe(true);
    expect(all.logo).toBe(all.logos[0]);
    expect(all.logos[1]!.x).toBeLessThan(all.logos[0]!.x);
    expect(all.logos[2]!.x).toBeLessThan(all.logos[1]!.x);
    expect(all.sticker!.x + all.sticker!.size).toBeLessThanOrEqual(all.width - all.pad);
    expect(all.sticker!.y + all.sticker!.size).toBeLessThanOrEqual(all.height - all.pad);
    const wide = layout('landscape', 'Sale', { ...none, photo: true, logo: true, logo2: true });
    expect(wide.logos[1]!.x).toBeGreaterThan(wide.logos[0]!.x);
    expect(wide.logos[2]).toBeNull();
    expect(wide.sticker).toBeNull();
  });

  it('moves the parts that were placed, and leaves the others where they are', () => {
    const auto = layout('square', 'Sale', { button: true, photo: false, logo: true, sticker: true });
    const moved = layout('square', 'Sale', { button: true, photo: false, logo: true, sticker: true, free: { headline: { x: 50, y: 25 }, logo: { x: 10, y: 10 }, sticker: { x: 1, y: 2 }, logo2: { x: 9, y: 9 } } });
    expect(moved.headline).toMatchObject({ x: 540, y: 270, size: auto.headline.size });
    expect(moved.logo).toMatchObject({ x: 108, y: 108, size: auto.logo!.size });
    expect(moved.sticker).toMatchObject({ x: 11, y: 22 });
    expect(moved.button).toEqual(auto.button);
    expect(moved.logos[1]).toBeNull();
    expect(layout('square', 'Sale', { ...none, free: null }).headline).toEqual(layout('square', 'Sale', none).headline);
  });

  it('says where every part is, in percent', () => {
    const full = toFree(layout('square', 'Sale', { button: true, photo: false, logo: true, logo2: true, logo3: true, sticker: true }));
    expect(Object.keys(full)).toEqual(['headline', 'button', 'logo', 'logo2', 'logo3', 'sticker']);
    expect(full.headline!.x).toBe(7);
    expect(Object.keys(toFree(layout('square', 'Sale', none)))).toEqual(['headline']);
  });
});

class FakeImage {
  width = 400;
  height = 200;
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  set src(_v: string) {
    setTimeout(() => this.onload?.(), 0);
  }
}

class FakeXhr {
  status = 200;
  responseText = JSON.stringify({ id: 'f10', name: 'x.png', mime: 'image/png', size: 100 });
  upload = { onprogress: null };
  onload: (() => void) | null = null;
  open() { /* the address is not checked here */ }
  setRequestHeader() { /* headers are not checked here */ }
  send() { setTimeout(() => this.onload?.(), 0); }
}

const fakeContext = () => ({
  fillStyle: '', font: '', textAlign: '', textBaseline: '',
  fillRect: vi.fn(), drawImage: vi.fn(), fillText: vi.fn(), beginPath: vi.fn(), roundRect: vi.fn(), fill: vi.fn(),
  measureText: (s: string) => ({ width: s.length * 40 }),
});

const choose = async (dialog: HTMLElement, label: string, option: string) => {
  await userEvent.click(within(dialog).getByLabelText(label));
  await userEvent.click(await screen.findByRole('option', { name: option }));
};

const openNew = async (routes: Record<string, unknown> = {}) => {
  const api = mockApi({ [`GET ${API}/m/banners`]: page([]), [`GET ${API}/m/media`]: page(library), [`POST ${API}/m/banners`]: record({}, { id: 'b9' }), ...routes });
  renderPage(<Banners title="Banners" />, { definition, session: member });
  await userEvent.click(await screen.findByRole('button', { name: 'New banner' }));
  return { api, dialog: screen.getByRole('dialog') };
};

describe('The banner editor with logos, a sticker and free placement', () => {
  it('draws three logos and a sticker, and keeps where each part was put', async () => {
    const ctx = fakeContext();
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(ctx as never);
    vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation(function (cb: BlobCallback) { cb(new Blob(['png'], { type: 'image/png' })); });
    vi.stubGlobal('Image', FakeImage);
    vi.stubGlobal('XMLHttpRequest', FakeXhr);
    const { api, dialog } = await openNew();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Pictures' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Button and layout' }));
    await userEvent.type(within(dialog).getByLabelText(/^Name/), 'Spring sale');
    await userEvent.type(within(dialog).getByLabelText(/^Headline/), 'Spring sale is on');
    await userEvent.type(within(dialog).getByLabelText(/^Button text/), 'Shop now');
    await choose(dialog, 'Logo', 'Brand logo');
    await choose(dialog, 'Second logo', 'Partner logo');
    await choose(dialog, 'Third logo', 'Sponsor logo');
    await choose(dialog, 'Sticker', 'Sale sticker');
    const preview = within(dialog).getByRole('img', { name: 'Banner preview: Spring sale is on' });
    expect(preview.querySelectorAll('img')).toHaveLength(4);
    await choose(dialog, 'Text sits', 'At the bottom');
    const text = within(preview).getByText('Spring sale is on');
    const before = getComputedStyle(text).top;
    await choose(dialog, 'Layout', 'Free: place each part');
    expect(within(dialog).queryByLabelText('Text sits')).toBeNull();
    expect(within(dialog).getAllByRole('slider')).toHaveLength(12);
    expect(getComputedStyle(text).top).toBe(before);
    fireEvent.change(within(dialog).getByRole('slider', { name: 'Headline across' }), { target: { value: '40' } });
    fireEvent.change(within(dialog).getByRole('slider', { name: 'Sticker down' }), { target: { value: '10' } });
    expect(getComputedStyle(text).left).toBe('40%');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Save banner' }));
    await vi.waitFor(() => expect(api.to(`POST ${API}/m/banners`)).toHaveLength(1));
    const values = (api.to(`POST ${API}/m/banners`)[0]?.body as { values: Record<string, unknown> }).values;
    expect(values).toMatchObject({ logo: 'm1', logo2: 'm2', logo3: 'm3', sticker: 'm4', placement: 'free', textAt: 'bottom', image: { id: 'f10' } });
    const design = JSON.parse(values.design as string) as { free: Record<string, { x: number; y: number }> };
    expect(design.free.headline!.x).toBe(40);
    expect(design.free.sticker!.y).toBe(10);
    expect(Object.keys(design.free)).toEqual(['headline', 'button', 'logo', 'logo2', 'logo3', 'sticker']);
    expect(ctx.drawImage).toHaveBeenCalledTimes(4);
  });

  it('opens a banner with its parts where they were put', async () => {
    const placed = record({ name: 'Placed', size: 'square', headline: 'Hello', placement: 'free', textAt: 'middle', logo: 'm1', design: JSON.stringify({ free: { headline: { x: 30, y: 40 } } }) }, { id: 'b2' });
    const plain = record({ name: 'Plain', headline: 'Hi', placement: 'auto', textAt: 'sideways', design: '{}' }, { id: 'b3' });
    const api = mockApi({ [`GET ${API}/m/banners`]: page([placed, plain]), [`GET ${API}/m/media`]: page(library), [`PUT ${API}/m/banners/b2`]: placed });
    renderPage(<Banners title="Banners" />, { definition, session: member });
    await userEvent.click((await screen.findAllByRole('button', { name: 'Edit' }))[0]!);
    let dialog = screen.getByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Button and layout' }));
    expect(within(dialog).getByRole('slider', { name: 'Headline across' })).toHaveValue('30');
    expect(within(dialog).getByRole('slider', { name: 'Headline down' })).toHaveValue('40');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await userEvent.click(screen.getAllByRole('button', { name: 'Edit' })[1]!);
    dialog = screen.getByRole('dialog');
    expect(within(dialog).queryAllByRole('slider')).toHaveLength(0);
    expect(within(dialog).getByLabelText('Text sits')).toHaveTextContent('At the top');
    expect(api.to(`PUT ${API}/m/banners/b2`)).toHaveLength(0);
  });

  it('drafts the words and the look with AI, and says when it cannot', async () => {
    const { api, dialog } = await openNew({ [`POST ${API}/banners/design`]: { status: 502, body: { error: 'The AI is busy' } } });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Button and layout' }));
    await userEvent.click(within(dialog).getByRole('button', { name: 'Draft with AI' }));
    const ask = within(dialog).getByRole('button', { name: 'Suggest words and look' });
    expect(ask).toBeDisabled();
    await userEvent.type(within(dialog).getByLabelText('What is the banner for?'), 'Friday classes');
    await userEvent.click(ask);
    expect(await within(dialog).findByText('The AI is busy')).toBeInTheDocument();
    expect(api.to(`POST ${API}/banners/design`)[0]?.body).toEqual({ brief: 'Friday classes', size: 'portrait' });
    api.set(`POST ${API}/banners/design`, { size: 'story', headline: 'Friday classes', ctaText: 'Book now', style: 'night', textAt: 'bottom' });
    await userEvent.click(within(dialog).getByRole('button', { name: 'Suggest words and look' }));
    await waitFor(() => expect(within(dialog).getByLabelText(/^Headline/)).toHaveValue('Friday classes'));
    expect(within(dialog).getByLabelText(/^Button text/)).toHaveValue('Book now');
    expect(within(dialog).getByLabelText('Size')).toHaveTextContent('Story 1080×1920');
    expect(within(dialog).getByLabelText('Look')).toHaveTextContent('Night');
    expect(within(dialog).getByLabelText('Text sits')).toHaveTextContent('At the bottom');
    expect(within(dialog).queryByLabelText('What is the banner for?')).toBeNull();
    // What the editor does not offer is left as it is.
    await userEvent.click(within(dialog).getByRole('button', { name: 'Draft with AI' }));
    api.set(`POST ${API}/banners/design`, { size: 'huge', headline: 'Hi', ctaText: '', style: 'neon', textAt: 'top' });
    await userEvent.type(within(dialog).getByLabelText('What is the banner for?'), 'More');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Suggest words and look' }));
    await waitFor(() => expect(within(dialog).getByLabelText(/^Headline/)).toHaveValue('Hi'));
    expect(within(dialog).getByLabelText('Size')).toHaveTextContent('Story 1080×1920');
    expect(within(dialog).getByLabelText('Look')).toHaveTextContent('Night');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Draft with AI' }));
    await userEvent.click(within(dialog).getAllByRole('button', { name: 'Close' }).at(-1)!);
    expect(within(dialog).getByRole('button', { name: 'Draft with AI' })).toBeInTheDocument();
  });
});
