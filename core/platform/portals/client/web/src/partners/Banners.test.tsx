import { checkForm, mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BannerKit, SentFile } from './api.ts';
import { draw, inkOn, SIZES, type Kit, type Picture } from './banner.ts';
import { Banners } from './Banners.tsx';
import { bannerSchema } from './schemas.ts';

const at = '/api/partner/acme/rao';
const kit: BannerKit = { name: 'Rao Foods', maxMb: 1, tagline: '', colour: '', logo: null, photo: null };
const png = (bytes = 'x') => new File([bytes], 'logo.png', { type: 'image/png' });

/** A canvas that keeps what was drawn. Every letter is as wide as half the type. */
function paper() {
  const texts: Array<{ text: string; colour: string; y: number; size: number }> = [];
  const [rects, images]: [number[][], unknown[][]] = [[], []];
  const sizeOf = () => Number(/(\d+)px/.exec(ctx.font)![1]);
  const ctx = {
    font: '10px x', fillStyle: '', textBaseline: '',
    fillRect: (...r: number[]) => rects.push(r), drawImage: (...i: unknown[]) => images.push(i), measureText: (s: string) => ({ width: s.length * sizeOf() * 0.5 }),
    fillText: (text: string, _x: number, y: number) => texts.push({ text, colour: ctx.fillStyle, y, size: sizeOf() }),
  };
  return { ctx: ctx as unknown as CanvasRenderingContext2D, texts, rects, images };
}
const picture = (w: number, h: number) => ({ naturalWidth: w, naturalHeight: h }) as Picture;
const full: Kit = { name: 'Rao Foods', tagline: 'Fresh bread every single morning of the year', colour: '#102040', logo: picture(400, 100), photo: picture(800, 600) };

describe('drawing a banner', () => {
  it('chooses the ink that reads better on the colour', () => {
    expect([inkOn('#102040'), inkOn('#ffe000')]).toEqual(['#ffffff', '#000000']);
  });

  it.each(SIZES)('keeps every word inside the picture of $id', (size) => {
    const p = paper();
    draw(p.ctx, size, full);
    expect(p.rects[0]).toEqual([0, 0, size.w, size.h]);
    expect(p.images).toHaveLength(2);
    expect(p.texts.map((x) => x.text).join(' ')).toBe(`${full.tagline} ${full.name}`);
    for (const x of p.texts) {
      expect(x.y + x.size).toBeLessThanOrEqual(size.h);
      expect(x.colour).toBe('#ffffff');
    }
  });

  it('makes the name the headline without a line of words, and cuts what never fits', () => {
    const p = paper();
    draw(p.ctx, SIZES[0]!, { ...full, tagline: '', logo: null, photo: null });
    expect(p.texts.map((x) => x.text)).toEqual(['Rao Foods']);
    const q = paper();
    draw(q.ctx, SIZES[3]!, { ...full, tagline: `${'W'.repeat(100)} ${'many words '.repeat(60)}`.trim() });
    expect(q.texts.length).toBeGreaterThan(1);
    expect(q.texts.every((x) => x.y < SIZES[3]!.h)).toBe(true);
  });
});

describe('the banners of a partner', () => {
  let loaded: Array<{ src: string }>;
  beforeEach(() => {
    loaded = [];
    vi.stubGlobal('Image', class {
      naturalWidth = 10; naturalHeight = 10; onload = () => {}; #src = '';
      get src() { return this.#src; }
      set src(v: string) { this.#src = v; loaded.push(this); setTimeout(() => this.onload()); }
    });
  });
  afterEach(() => { vi.restoreAllMocks(); });
  const send = vi.fn(async (): Promise<SentFile> => ({ id: 'f1', name: 'logo.png', mime: 'image/png', size: 1 }));
  const open = () => renderPage(<Banners path={at} send={send} />);

  it('keeps pictures, words and colour, and shows them at once', async () => {
    const p = paper();
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(p.ctx as never);
    const saved = { ...kit, tagline: 'Fresh bread', colour: '#102040', logo: `${at}/banner/logo?v=2` };
    const api = mockApi({ [`GET ${at}/banner`]: { ...kit, photo: `${at}/banner/photo?v=1` }, [`PUT ${at}/banner`]: saved });
    open();
    const form = await screen.findByRole('form', { name: 'What your banners are made of' });
    const logo = within(form).getByLabelText('Logo');
    await userEvent.upload(logo, png('x'.repeat(1024 * 1024 + 1)));
    expect(await within(form).findByRole('alert')).toHaveTextContent('Use a picture of at most 1 MB.');
    send.mockRejectedValueOnce(new Error('Not now'));
    await userEvent.upload(logo, png());
    await waitFor(() => expect(within(form).getByRole('alert')).not.toHaveTextContent('at most'));
    fireEvent.change(logo, { target: { files: [] } });
    await userEvent.upload(logo, png());
    expect(await within(form).findByRole('img', { name: 'Logo' })).toHaveAttribute('src', expect.stringMatching(/^data:image\/png/));
    await userEvent.click(within(form).getByRole('button', { name: 'Take away: Photo' }));
    await userEvent.type(within(form).getByLabelText(/A line about you/), 'Fresh bread');
    expect(await screen.findByRole('img', { name: 'Your banner: Fresh bread, Rao Foods' })).toBeInTheDocument();
    await waitFor(() => expect(p.images.length).toBeGreaterThan(0));
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Saved.')).toBeInTheDocument();
    const body = api.to(`PUT ${at}/banner`)[0]!.body;
    expect(body).toMatchObject({ tagline: 'Fresh bread', logo: 'f1', photo: '', colour: expect.stringMatching(/^#[0-9a-f]{6}$/i) });
    await userEvent.type(within(form).getByLabelText(/A line about you/), '!');
    await userEvent.click(within(form).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(api.to(`PUT ${at}/banner`)).toHaveLength(2));
    expect(api.to(`PUT ${at}/banner`)[1]!.body).toEqual({ tagline: 'Fresh bread!', colour: '#102040' });
  });

  it('downloads the size that was chosen', async () => {
    mockApi({ [`GET ${at}/banner`]: { ...kit, colour: '#102040' } });
    let made: Blob | null = new Blob(['x']);
    vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((done) => done(made));
    URL.createObjectURL = vi.fn(() => 'blob:x');
    URL.revokeObjectURL = vi.fn();
    const names: string[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) { names.push(this.download); });
    open();
    await userEvent.click(await screen.findByLabelText('Size'));
    await userEvent.click(await screen.findByRole('option', { name: 'Story (1080 × 1920)' }));
    expect(screen.getByRole('img', { name: 'Your banner: Rao Foods' })).toHaveAttribute('height', '1920');
    await userEvent.click(screen.getByRole('button', { name: 'Download as PNG' }));
    expect(names).toEqual(['banner-story.png']);
    made = null;
    await userEvent.click(screen.getByRole('button', { name: 'Download as PNG' }));
    expect(await screen.findByText(/The banner could not be made/)).toBeInTheDocument();
  });

  it('says when it could not load, and refuses an odd colour', async () => {
    mockApi({ [`GET ${at}/banner`]: { status: 500, body: { error: 'Broken' } } });
    open();
    expect(await screen.findByText('Broken')).toBeInTheDocument();
    expect(checkForm(bannerSchema, { tagline: '', colour: 'red', logo: {}, photo: {} }).errors).toEqual({ colour: 'Choose a colour, like #d10f49.' });
  });
});
