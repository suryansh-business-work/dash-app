import { useTheme } from '@mui/material/styles';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import { useBrand } from '../brand/brand.ts';
import { COLOR_THEMES, themePalette } from '../brand/colorThemes.ts';
import { COLORS_KEY, COOKIE, cookieValue, DENSITY_KEY } from '../colorMode.tsx';
import { session } from '../test/fixtures.ts';
import { renderPage } from '../testing.tsx';
import { paletteOf } from '../theme.ts';
import type { Brand } from '../types.ts';
import { UserMenu } from './UserMenu.tsx';

const brand: Brand = {
  name: '', tagline: '', emailFooter: '', supportEmail: '', supportPhone: '', primary: '', accent: '#0a5c36', primaryDark: '', accentDark: '',
  website: '', termsUrl: '', privacyUrl: '', colorMode: 'system', tokens: { light: {}, dark: {} }, logo: null, logoDark: null, favicon: null, emailLogo: null,
};

afterEach(() => {
  for (const name of [COOKIE, COLORS_KEY, DENSITY_KEY]) document.cookie = `${name}=; Path=/; Max-Age=0`;
  window.localStorage.clear();
});

function Page({ own = null }: Readonly<{ own?: Brand | null }>) {
  useBrand(own);
  return <><UserMenu session={session} org={{ ...session.orgs[0]!, brand: own }} /><output aria-label="accent">{paletteOf(useTheme()).accent}</output></>;
}
const accent = () => screen.getByLabelText('accent').textContent;
const open = async () => {
  await userEvent.click(screen.getByRole('button', { name: /Account/ }));
  await userEvent.click(screen.getByRole('menuitem', { name: 'Settings' }));
  return within(await screen.findByRole('dialog', { name: 'Settings' }));
};

describe('Settings in the account menu', () => {
  it('changes the theme, the mode and the spacing at once, for every portal', async () => {
    renderPage(<Page />);
    const settings = await open();
    const themes = within(settings.getByRole('radiogroup', { name: 'Theme' }));
    expect(themes.getAllByRole('radio')).toHaveLength(COLOR_THEMES.length);
    expect(themes.getByRole('radio', { name: 'DashApp' })).toBeChecked();

    await userEvent.click(themes.getByRole('radio', { name: 'Forest' }));
    expect(accent()).toBe(themePalette('forest', 'light').accent);
    expect(cookieValue(document.cookie, COLORS_KEY)).toBe('forest');

    await userEvent.click(within(settings.getByRole('radiogroup', { name: 'Light or dark' })).getByRole('radio', { name: 'Dark' }));
    expect(accent()).toBe(themePalette('forest', 'dark').accent);

    const compact = settings.getByRole('switch', { name: 'Compact' });
    await userEvent.click(compact);
    expect(cookieValue(document.cookie, DENSITY_KEY)).toBe('compact');
    await userEvent.click(compact);
    expect(cookieValue(document.cookie, DENSITY_KEY)).toBe('comfortable');
    await userEvent.click(settings.getByRole('button', { name: 'Close' }));
  });

  it.each([['colours', brand], ['colours for dark only', { ...brand, accent: '', tokens: { light: {}, dark: { text: '#ffffff' } } }]])('leaves the colours to an organization with %s, until the person chooses', async (_, own) => {
    renderPage(<Page own={own} />);
    const usual = accent();
    const settings = await open();
    expect(settings.getByRole('radio', { name: 'Brand colours' })).toBeChecked();
    await userEvent.click(settings.getByRole('radio', { name: 'Ocean' }));
    expect(accent()).toBe(themePalette('ocean', 'light').accent);
    await userEvent.click(settings.getByRole('radio', { name: 'Brand colours' }));
    expect(accent()).toBe(usual);
    expect(cookieValue(document.cookie, COLORS_KEY)).toBe('brand');
  });
});
