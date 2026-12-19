/**
 * The server's checks of the login pages (each organization's own, and the standard one). The web forms check the same
 * with Yup (src/forms/loginPage.ts); src/forms/parity.test.ts compares the two.
 */
import { z } from 'zod';
import { isEmail } from '../email.ts';
import { toSlug } from '../validate.ts';
import { HEX, IMAGE_SIDES, isReservedLink, isSupportTarget, LINK_MAX, LINK_MIN, LOGIN_IMAGE_MAX_BYTES, LOGIN_IMAGE_TYPES, LOGIN_LOGO_MAX_BYTES, PANEL_TEXT_MAX, PANEL_TITLE_MAX } from './loginPageRules.ts';

export * from './loginPageRules.ts';

export const linkSlugSchema = z
  .string()
  .trim()
  .toLowerCase()
  .min(LINK_MIN, `Use at least ${LINK_MIN} characters`)
  .max(LINK_MAX, `Use at most ${LINK_MAX} characters`)
  .regex(/^[a-z0-9]+(-[a-z0-9]+)*$/, 'Use lowercase letters, digits and single dashes between them')
  .refine((slug) => !isReservedLink(slug), 'This word is reserved. Choose another');

/** A link from the organization's name; `attempt` 2, 3, … adds a number for when the plain one is taken. */
export function linkFromName(name: string, attempt = 1): string {
  const cut = (value: string, length: number) => value.slice(0, length).replace(/-+$/, '');
  let base = cut(toSlug(name), LINK_MAX);
  if (base.length < LINK_MIN || isReservedLink(base)) base = cut(`${base.replaceAll('dashapp', '').replace(/-{2,}/g, '-').replace(/^-+|-+$/g, '') || 'our'}-team`, LINK_MAX);
  const suffix = attempt > 1 ? `-${attempt}` : '';
  return `${cut(base, LINK_MAX - suffix.length)}${suffix}`;
}

// ── The settings ─────────────────────────────────────────────────────────────────────────────────────────────────────

/** The picture side of the page: the same for an organization's page and the standard one. */
const panelShape = {
  imageAlt: z.string().trim().max(160, 'Use 160 characters or fewer'),
  imageSide: z.enum(IMAGE_SIDES),
  /** On the frosted panel over the picture; empty shows the organization's name, or the standard words. */
  panelTitle: z.string().trim().max(PANEL_TITLE_MAX, `Use ${PANEL_TITLE_MAX} characters or fewer`),
  panelText: z.string().trim().max(PANEL_TEXT_MAX, `Use ${PANEL_TEXT_MAX} characters or fewer`),
};

const fields = z.object({
  enabled: z.boolean(),
  /** The part after /login/; '' until a link is created. */
  slug: z.union([z.literal(''), linkSlugSchema], { error: 'Enter a link' }),
  heading: z.string().trim().max(80, 'Use 80 characters or fewer'),
  text: z.string().trim().max(300, 'Use 300 characters or fewer'),
  ...panelShape,
  brandColor: z.string().trim().toLowerCase().regex(HEX, 'Use a colour such as #4a1fb8'),
  /** A typed email address becomes mailto:. */
  support: z.string().trim().max(300, 'Use 300 characters or fewer')
    .transform((value) => (isEmail(value) ? `mailto:${value}` : value))
    .refine(isSupportTarget, 'Enter an email address or a link that starts with https://'),
  /** Show "Create an account" for invited people. Email and password sign-in is always there. */
  showSignUp: z.boolean(),
});

const linkWhenOn = {
  check: (value: { enabled: boolean; slug: string }) => !value.enabled || value.slug !== '',
  params: { path: ['slug'], message: 'Create the link before you switch the page on' },
};

export const loginPageSchema = fields.refine(linkWhenOn.check, linkWhenOn.params);
export type LoginPageSettings = z.infer<typeof fields>;

const file = (maxBytes: number) =>
  z.object({ mime: z.enum(LOGIN_IMAGE_TYPES, 'Use a PNG, JPEG or WebP image'), data: z.string().max(Math.ceil(maxBytes / 3) * 4 + 4, 'The image is too large') });

/** Images in a save: left out: keep, null: remove. Without a dark one, the light one is used in both themes. */
const pictures = {
  version: z.number().int().min(0),
  image: file(LOGIN_IMAGE_MAX_BYTES).nullable().optional(),
  imageDark: file(LOGIN_IMAGE_MAX_BYTES).nullable().optional(),
};

/** What the form sends: the settings, the version it was loaded with, and the images. */
export const loginPageSaveSchema = fields
  .extend({ ...pictures, logo: file(LOGIN_LOGO_MAX_BYTES).nullable().optional() })
  .refine(linkWhenOn.check, linkWhenOn.params);

// ── One portal's own look on that page (portalLooks.ts) ──────────────────────────────────────────────────────────────

/** Empty fields fall back to the organization's page. */
export const portalLookSchema = z.object({
  heading: fields.shape.heading, text: fields.shape.text, panelTitle: panelShape.panelTitle, panelText: panelShape.panelText, imageAlt: panelShape.imageAlt,
  brandColor: z.union([z.literal(''), fields.shape.brandColor], { error: 'Use a colour such as #4a1fb8' }),
});
export type PortalLookSettings = z.infer<typeof portalLookSchema>;
export const portalLookSaveSchema = portalLookSchema.extend({ version: pictures.version, image: pictures.image });

// ── The standard page (/signin), set by super-admins ─────────────────────────────────────────────────────────────────

export const standardPageSchema = z.object(panelShape);
export type StandardPageSettings = z.infer<typeof standardPageSchema>;
export const standardPageSaveSchema = standardPageSchema.extend(pictures);
