import type { LoginPageSettings, LoginPanel, PublicLoginPage, StandardPageSettings } from '../../../../server/platform/loginPageRules.ts';
import type { LoginPageView } from '../../../../server/platform/loginPages.ts';
import { check } from '../../../forms/check.ts';
import { brandColor, support } from '../../../forms/loginPage.ts';
import type { ImageName } from './useSetupForm.ts';

/** People type and read an email address; the server keeps it as a mailto: link. */
export const toForm = (settings: LoginPageSettings): LoginPageSettings => ({ ...settings, support: settings.support.replace(/^mailto:/, '') });

/** The pictures as picked: undefined keeps the saved one, null removes it. */
type Images = Partial<Record<ImageName, { url: string } | null | undefined>>;
const pick = (change: { url: string } | null | undefined, saved: string | null) => (change === undefined ? saved : (change?.url ?? null));

/** The picture side as it would show right now. */
export function panelOf(view: { imageUrl: string | null; imageDarkUrl: string | null }, values: StandardPageSettings, images: Images): LoginPanel {
  return {
    imageUrl: pick(images.image, view.imageUrl), imageDarkUrl: pick(images.imageDark, view.imageDarkUrl), imageAlt: values.imageAlt.trim(), imageSide: values.imageSide,
    panelTitle: values.panelTitle.trim(), panelText: values.panelText.trim(),
  };
}

/** What the page would show right now. A colour or contact that is not valid yet is left as it was saved, or left out. */
export function previewOf(view: Pick<LoginPageView, 'org' | 'settings' | 'imageUrl' | 'imageDarkUrl' | 'logoUrl'>, values: LoginPageSettings, images: Images): PublicLoginPage {
  const color = check(brandColor, values.brandColor);
  const contact = check(support, values.support);
  return {
    ...panelOf(view, values, images),
    name: view.org.name, heading: values.heading.trim(), text: values.text.trim(), showSignUp: values.showSignUp,
    brandColor: 'value' in color ? color.value : view.settings.brandColor,
    support: 'value' in contact ? contact.value : '',
    logoUrl: pick(images.logo, view.logoUrl) ?? view.org.logoUrl, termsUrl: view.org.termsUrl, privacyUrl: view.org.privacyUrl,
  };
}
