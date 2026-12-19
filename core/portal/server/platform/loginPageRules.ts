/**
 * What the login pages are made of, without Zod: limits, colours, reserved links, defaults. The server's checks
 * (loginPageSchemas.ts) and the web pages, which check with Yup (src/forms), both build on it.
 */
import { isEmail } from '../email.ts';
import type { LoginPageSettings, PortalLookSettings, StandardPageSettings } from './loginPageSchemas.ts';

export type { LoginPageSettings, PortalLookSettings, StandardPageSettings };

export const LOGIN_IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/webp'] as const;
/** Two of these and a logo, as base64, must fit in one request (3 MB in http.ts, 4 MB in nginx). */
export const LOGIN_IMAGE_MAX_BYTES = 900 * 1024;
export const LOGIN_LOGO_MAX_BYTES = 256 * 1024;

export const IMAGE_SIDES = ['left', 'right', 'full'] as const;
export type ImageSide = (typeof IMAGE_SIDES)[number];

export const LINK_MIN = 3;
export const LINK_MAX = 40;

/** Words that would read as a page of DashApp itself. Anything with "dashapp" in it is refused too. */
const RESERVED = new Set([
  'about', 'account', 'accounts', 'admin', 'administrator', 'api', 'app', 'apps', 'assets', 'auth', 'billing', 'default',
  'example', 'forgot', 'help', 'home', 'invite', 'login', 'logout', 'mail', 'new', 'null', 'official', 'organization',
  'organizations', 'password', 'platform', 'portal', 'portals', 'privacy', 'profile', 'public', 'reset', 'root',
  'security', 'settings', 'signin', 'sign-in', 'signout', 'sign-out', 'signup', 'sign-up', 'sso', 'static', 'status',
  'super-admin', 'superadmin', 'support', 'system', 'terms', 'test', 'undefined', 'verify', 'www',
]);

export const isReservedLink = (slug: string): boolean => RESERVED.has(slug) || slug.includes('dashapp');

// ── Colour ───────────────────────────────────────────────────────────────────────────────────────────────────────────

export const HEX = /^#[0-9a-f]{6}$/;

function luminance(hex: string): number {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((i) => {
    const c = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio of two #rrggbb colours, 1 to 21. */
export function contrast(a: string, b: string): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

/**
 * The text colour on a brand colour: white when it reaches 4.5:1, otherwise black. One of the two always does (the
 * worst case is 4.58:1), so every brand colour gives a readable button.
 */
export function textOn(color: string): '#ffffff' | '#000000' {
  return contrast(color, '#ffffff') >= 4.5 ? '#ffffff' : '#000000';
}

/**
 * The frosted panel over the picture. People choose any picture, so the panel itself must keep its text readable: it
 * is opaque enough for 4.5:1 on the worst backdrop (black under the light panel, white under the dark one; blurring a
 * picture never leaves that range). loginPageSchemas.test.ts does the sum.
 */
export const PANEL = {
  light: { color: '#ffffff', opacity: 0.72, title: '#121016', text: '#3a3642', border: 'rgba(255, 255, 255, 0.65)' },
  dark: { color: '#121016', opacity: 0.72, title: '#ffffff', text: '#dcd8e2', border: 'rgba(255, 255, 255, 0.18)' },
} as const;

/** What a colour of this opacity looks like over a backdrop. */
export function over(color: string, opacity: number, backdrop: string): string {
  const mix = (i: number) => Math.round(Number.parseInt(color.slice(i, i + 2), 16) * opacity + Number.parseInt(backdrop.slice(i, i + 2), 16) * (1 - opacity));
  return `#${[1, 3, 5].map((i) => mix(i).toString(16).padStart(2, '0')).join('')}`;
}

// ── Support contact ──────────────────────────────────────────────────────────────────────────────────────────────────

/** '' or a mailto: address without extra headers, or an https link without a user name in it. */
export function isSupportTarget(value: string): boolean {
  if (value === '') return true;
  if (value.startsWith('mailto:')) return isEmail(value.slice('mailto:'.length));
  if (!URL.canParse(value)) return false;
  const url = new URL(value);
  return url.protocol === 'https:' && !url.username && !url.password && url.hostname.includes('.');
}

/** What people read for a support link: the email address, or the site's name. */
export function supportLabel(target: string): string {
  if (target.startsWith('mailto:')) return target.slice('mailto:'.length);
  return URL.canParse(target) ? new URL(target).hostname.replace(/^www\./, '') : target;
}

// ── Limits and defaults ──────────────────────────────────────────────────────────────────────────────────────────────

export const PANEL_TITLE_MAX = 60;
export const PANEL_TEXT_MAX = 140;

const DEFAULT_PANEL = { imageAlt: '', imageSide: 'left', panelTitle: '', panelText: '' } as const;

export const DEFAULT_SETTINGS: LoginPageSettings = {
  enabled: false, slug: '', heading: '', text: '', ...DEFAULT_PANEL, brandColor: '#4a1fb8', support: '', showSignUp: true,
};

export const EMPTY_LOOK: PortalLookSettings = { heading: '', text: '', panelTitle: '', panelText: '', imageAlt: '', brandColor: '' };

export const DEFAULT_STANDARD: StandardPageSettings = DEFAULT_PANEL;

/** The words on the standard page's panel until a super-admin writes others. */
export const STANDARD_PANEL = {
  title: 'One sign-in for every portal.',
  text: 'CRM, HR, finance, support and the rest of your organization open with the same account.',
};

/** The picture side as the page draws it. */
export type LoginPanel = { imageUrl: string | null; imageDarkUrl: string | null; imageAlt: string; imageSide: ImageSide; panelTitle: string; panelText: string };

/** What a visitor of /login/<slug> gets: only what the page shows. */
export type PublicLoginPage = LoginPanel & {
  name: string; heading: string; text: string; brandColor: string; logoUrl: string | null; support: string; showSignUp: boolean;
  /** The organization's own pages, or '' (legalLinks.ts). */
  termsUrl: string; privacyUrl: string;
};
