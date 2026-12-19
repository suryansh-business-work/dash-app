import { useTheme } from '@mui/material/styles';
import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { ColorModeProvider, COOKIE, STORAGE_KEY, useColorMode } from '../colorMode.tsx';
import { Footer } from '../shell/Footer.tsx';
import { session } from '../test/fixtures.ts';
import { palettes, paletteOf, type Mode, type Palette } from '../theme.ts';
import type { Brand, SessionOrg } from '../types.ts';
import { BrandLogo } from './BrandLogo.tsx';
import { brandName, useBrand } from './brand.ts';
import { brandPalette, contrast, mix, READABLE } from './palette.ts';

const none: Brand = {
  name: '', tagline: '', emailFooter: '', supportEmail: '', supportPhone: '', primary: '', accent: '', primaryDark: '', accentDark: '',
  website: '', termsUrl: '', privacyUrl: '', colorMode: 'system', tokens: { light: {}, dark: {} }, logo: null, logoDark: null, favicon: null, emailLogo: null,
};
const acme: SessionOrg = session.orgs[0]!;

afterEach(() => {
  document.cookie = `${COOKIE}=; Path=/; Max-Age=0`;
  window.localStorage.clear();
});

/** Every pair of a text and what it stands on that is too close; the app's own colours are left out. */
function unreadable(p: Palette, base: Palette): string[] {
  const grounds = [p.page, p.card, p.raised, p.sunken];
  const on = (key: keyof Palette, all: string[], least = READABLE) => (p[key] === base[key] ? [] : all).filter((ground) => contrast(p[key], ground) < least).map((ground) => `${key} ${p[key]} on ${ground}`);
  const tint = p.hover.startsWith('rgb(255') ? 0.14 : 0.08;
  const tinted = (key: keyof Palette) => on(key, [...grounds, ...grounds.map((ground) => mix(ground, p[key], tint))]);
  return [
    ...(['text', 'textSecondary', 'textMuted', 'focus'] as const).flatMap((key) => on(key, grounds)),
    ...(['accent', 'accentText', 'violet', 'error', 'success', 'warning'] as const).flatMap(tinted),
    ...on('button', [p.page, p.card], 3), ...on('onButton', [p.button, p.buttonHover]), ...on('onAccent', [p.accent]),
  ];
}

describe('the colours of a brand', () => {
  it('measures contrast as WCAG does', () => {
    expect(contrast('#fff', '#000000')).toBeCloseTo(21);
    expect(contrast('#777777', '#ffffff')).toBeCloseTo(4.48, 2);
    expect(mix('#000', '#ffffff', 0.5)).toBe('#808080');
  });

  it('leaves the app its own without one', () => {
    expect(brandPalette(none, 'light')).toBeNull();
    expect(brandPalette({ ...none, tokens: { light: {}, dark: { text: '#ffffff' } } }, 'light')).toBeNull();
  });

  it('keeps every text readable, whatever was chosen', () => {
    const steps = ['00', '33', '80', 'cc', 'ff'];
    const colours = steps.flatMap((r) => steps.flatMap((g) => steps.map((b) => `#${r}${g}${b}`)));
    const bad = (['light', 'dark'] as const).flatMap((mode) => colours.flatMap((colour, i) => {
      const other = colours[(i * 37 + 11) % colours.length]!;
      const token = { background: colour, surface: other, text: colour, mutedText: other, border: colour, success: other, warning: colour, danger: other, info: colour };
      return [
        { ...none, primary: colour }, { ...none, accent: colour }, { ...none, primary: colour, accent: other, tokens: { light: token, dark: token } },
      ].flatMap((brand) => unreadable(brandPalette(brand, mode)!, palettes[mode]).map((what) => `${mode} ${colour}/${other}: ${what}`));
    }));
    expect(bad).toEqual([]);
  });

  it('takes a colour as it is where it can be read, and moves it where it cannot', () => {
    const light = brandPalette({ ...none, primary: '#0b5cad', accent: '#ffee00' }, 'light')!;
    expect(light).toMatchObject({ button: '#0b5cad', onButton: '#ffffff', violet: '#0b5cad', page: palettes.light.page, border: palettes.light.border });
    expect(light.accent).not.toBe('#ffee00');
    const dark = brandPalette({ ...none, primary: '#0b5cad', primaryDark: '#8ec5ff', accentDark: '#ffee00' }, 'dark')!;
    expect(dark).toMatchObject({ button: '#8ec5ff', onButton: '#000000', accent: '#ffee00' });
    expect(brandPalette({ ...none, primary: '#000000' }, 'light')!.buttonHover).not.toBe('#000000');
  });

  it('uses own surfaces, and the app’s where nothing could be read on them', () => {
    const own = brandPalette({ ...none, tokens: { light: { background: '#faf3e0', surface: '#fff', border: '#ddd' }, dark: {} } }, 'light')!;
    const noBorder = brandPalette({ ...none, tokens: { light: { surface: '#e0f0ff' }, dark: {} } }, 'light')!;
    expect(noBorder.border).not.toBe(palettes.light.border);
    expect(own).toMatchObject({ page: '#faf3e0', card: '#ffffff', border: '#dddddd', text: palettes.light.text });
    expect(own.accent).not.toBe(palettes.light.accent);
    const black = brandPalette({ ...none, tokens: { light: { background: '#111111', surface: '#222222' }, dark: {} } }, 'light')!;
    expect(black).toMatchObject({ page: palettes.light.page, card: palettes.light.card, sunken: palettes.light.sunken, accent: palettes.light.accent, accentText: palettes.light.accentText, focus: palettes.light.focus });
  });
});

function Probe({ brand }: Readonly<{ brand: Brand | null }>) {
  useBrand(brand);
  const theme = useTheme();
  return <output aria-label="theme">{`${useColorMode().mode} ${paletteOf(theme).button} ${theme.palette.background.default}`}</output>;
}
const shown = () => screen.getByLabelText('theme').textContent;

describe('wearing a brand', () => {
  const blue: Brand = { ...none, primary: '#0b5cad', colorMode: 'dark', favicon: '/brand/abc' };

  it('puts the colours on the page while the organization is open', () => {
    const view = render(<ColorModeProvider initial="light"><Probe brand={blue} /></ColorModeProvider>);
    expect(shown()).toBe('light #0b5cad #f6f5f8');
    expect(document.head.textContent).toContain('--dash-button:#0b5cad');
    view.rerender(<ColorModeProvider initial="light"><Probe brand={null} /></ColorModeProvider>);
    expect(shown()).toBe('light #121016 #f6f5f8');
  });

  it('opens in the brand’s mode until the person chooses one', () => {
    const view = render(<ColorModeProvider><Probe brand={blue} /></ColorModeProvider>);
    expect(shown()).toMatch(/^dark /);
    view.unmount();
    window.localStorage.setItem(STORAGE_KEY, 'light' satisfies Mode);
    render(<ColorModeProvider><Probe brand={blue} /></ColorModeProvider>);
    expect(shown()).toMatch(/^light /);
  });

  it('changes the tab icon and puts it back', () => {
    document.head.insertAdjacentHTML('beforeend', '<link rel="icon" type="image/svg+xml" href="/favicon.svg">');
    const link = document.querySelector('link[rel="icon"]')!;
    const view = render(<Probe brand={blue} />);
    expect(link.getAttribute('href')).toBe('/brand/abc');
    expect(link.hasAttribute('type')).toBe(false);
    view.unmount();
    expect([link.getAttribute('href'), link.getAttribute('type')]).toEqual(['/favicon.svg', 'image/svg+xml']);
    link.remove();
  });

  it('changes a tab icon that says nothing about itself', () => {
    document.head.insertAdjacentHTML('beforeend', '<link rel="icon">');
    const link = document.querySelector('link[rel="icon"]')!;
    const view = render(<Probe brand={blue} />);
    expect(link.getAttribute('href')).toBe('/brand/abc');
    view.unmount();
    expect([link.getAttribute('href'), link.hasAttribute('type')]).toEqual(['', false]);
    link.remove();
  });

  it('gives the brand’s name, else the organization’s', () => {
    expect(brandName(acme)).toBe(acme.name);
    expect(brandName({ ...acme, brand: none })).toBe(acme.name);
    expect(brandName({ ...acme, brand: { ...none, name: 'Acme Studio' } })).toBe('Acme Studio');
  });
});

describe('BrandLogo', () => {
  const draw = (brand: Partial<Brand> | null, mode: Mode) =>
    render(<ColorModeProvider initial={mode}><BrandLogo org={{ ...acme, brand: brand && { ...none, name: 'Acme Studio', ...brand } }} /></ColorModeProvider>);

  it('shows the logo of the mode, the other one on a plate', () => {
    draw({ logo: '/brand/l', logoDark: '/brand/d' }, 'dark').unmount();
    draw({ logo: '/brand/l', logoDark: '/brand/d' }, 'light');
    const img = screen.getByRole('img', { name: 'Acme Studio logo' });
    expect(img).toHaveAttribute('src', '/brand/l');
    expect(img).not.toHaveStyle({ backgroundColor: '#16141a' });
  });

  it('puts a logo for the other mode on a plate', () => {
    draw({ logo: '/brand/l' }, 'dark');
    expect(screen.getByRole('img', { name: 'Acme Studio logo' })).toHaveStyle({ backgroundColor: '#ffffff' });
  });

  it('puts a logo for dark pages on a dark plate', () => {
    draw({ logoDark: '/brand/d' }, 'light');
    expect(screen.getByRole('img', { name: 'Acme Studio logo' })).toHaveStyle({ backgroundColor: '#16141a' });
  });

  it('falls back to the avatar', () => {
    draw({ logo: '/brand/l' }, 'light');
    fireEvent.error(screen.getByRole('img', { name: 'Acme Studio logo' }));
    expect(screen.queryByRole('img', { name: 'Acme Studio logo' })).toBeNull();
  });

  it('is the avatar without a brand', () => {
    draw(null, 'light');
    expect(screen.queryByRole('img', { name: 'Acme Studio logo' })).toBeNull();
  });
});

describe('Footer', () => {
  it('links to the terms and the privacy policy of the organization', () => {
    render(<Footer brand={{ ...none, termsUrl: 'https://acme.com/terms', privacyUrl: 'https://acme.com/privacy' }} />);
    expect(screen.getByRole('link', { name: 'Terms' })).toHaveAttribute('href', 'https://acme.com/terms');
    expect(screen.getByRole('link', { name: 'Privacy' })).toHaveAttribute('href', 'https://acme.com/privacy');
  });
});
