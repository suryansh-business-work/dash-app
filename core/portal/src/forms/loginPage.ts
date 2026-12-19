/** Yup checks of the login page forms: the same rules and words as server/platform/loginPageSchemas.ts. */
import { boolean, mixed, object, string, type StringSchema } from 'yup';
import { isEmail } from '../../server/email.ts';
import { HEX, IMAGE_SIDES, isReservedLink, isSupportTarget, LINK_MAX, LINK_MIN, PANEL_TEXT_MAX, PANEL_TITLE_MAX, type ImageSide } from '../../server/platform/loginPageRules.ts';
import { check, fieldOf, text } from './check.ts';

/** The part after /login/. */
export const linkSlug = string().defined().trim().lowercase()
  .min(LINK_MIN, `Use at least ${LINK_MIN} characters`)
  .max(LINK_MAX, `Use at most ${LINK_MAX} characters`)
  .matches(/^[a-z0-9]+(-[a-z0-9]+)*$/, 'Use lowercase letters, digits and single dashes between them')
  .test('reserved', 'This word is reserved. Choose another', (slug) => !isReservedLink(slug));

const panel = {
  imageAlt: text(160), imageSide: mixed<ImageSide>().oneOf(IMAGE_SIDES).defined(), panelTitle: text(PANEL_TITLE_MAX), panelText: text(PANEL_TEXT_MAX),
};
const words = { heading: text(80), text: text(300) };
const COLOR = 'Use a colour such as #4a1fb8';

/** Nothing at all is fine; what is typed, also only spaces, has to pass. */
const emptyOr = (schema: StringSchema<string>) => fieldOf<string>((typed) => (typed === '' ? { value: '' } : check(schema, typed)));

export const brandColor = string().defined().trim().lowercase().matches(HEX, COLOR);
/** A typed email address becomes mailto:. */
export const support = text(300).transform((value: string) => (isEmail(value) ? `mailto:${value}` : value))
  .test('target', 'Enter an email address or a link that starts with https://', isSupportTarget);

export const loginPageForm = object({
  enabled: boolean().defined(),
  /** '' until a link is created, which is fine while the page is off. */
  slug: emptyOr(linkSlug).test('on', 'Create the link before you switch the page on', (value, { parent }) => !parent.enabled || value !== ''),
  ...words, ...panel, brandColor, support, showSignUp: boolean().defined(),
});
export const standardPageForm = object(panel);
/** One portal's own look: what stays empty comes from the organization's page. */
export const portalLookForm = object({
  ...words, panelTitle: panel.panelTitle, panelText: panel.panelText, imageAlt: panel.imageAlt,
  brandColor: emptyOr(brandColor),
});
