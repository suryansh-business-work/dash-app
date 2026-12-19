/**
 * Every organization can have its own login page at /login/<link>: its image, logo, texts and colour around the same
 * sign-in form. Owners and admins of the organization (and platform admins) set it up. The page only changes how
 * sign-in looks: the account, the password check and its limits are the same (auth.ts), and signing in through it never
 * adds anyone to the organization.
 */
import { PORT } from '../config.ts';
import { PUBLIC_MODE } from '../publicMode.ts';
import { HttpError, parseInput } from '../validate.ts';
import { portalIds } from './catalog.ts';
import { legalLinksOf, type LegalLinks } from './legalLinks.ts';
import { DEFAULT_SETTINGS, linkFromName, linkSlugSchema, loginPageSaveSchema, type LoginPageSettings, type PublicLoginPage } from './loginPageSchemas.ts';
import { IMAGE_PATH, loginPages, readImages, served, stamp, visitorLimit, WITHOUT_IMAGES, writePage, type ImageKind, type LoginPageDoc, type Served } from './loginPageStore.ts';
import { partnerOrgs } from './partners.ts';
import { portalLooks, publicPortalImage, withPortalLook } from './portalLooks.ts';
import { isMember, isPlatformAdmin, members, orgs, type OrgDoc } from './tenants.ts';

/** One answer for "no such link", "switched off" and "suspended", so the address tells nobody which it is. */
const notFound = () => new HttpError(404, 'Not found');

export const loginLinkBase = (): string => `${PUBLIC_MODE.origin ?? `http://localhost:${PORT}`}/login/`;

/**
 * The organization, when this person may set up its login page. People outside it get the same answer as for an
 * organization that does not exist.
 */
export async function manageable(org: string, email: string): Promise<Omit<OrgDoc, 'logo'> & { hasLogo: boolean }> {
  const doc = await orgs().findOne({ _id: org }, { projection: { 'logo.data': 0 } });
  const gone = new HttpError(404, 'No such organization');
  if (!doc) throw gone;
  if (!isPlatformAdmin(email)) {
    const member = await members().findOne({ _id: `${org}|${email.trim().toLowerCase()}` });
    if (!member) throw gone;
    if (member.role === 'member') throw new HttpError(403, 'Only owners and admins of this organization can set up its login page');
    if (doc.status !== 'active') throw new HttpError(403, 'This organization is suspended');
  }
  const { logo, ...rest } = doc;
  return { ...rest, hasLogo: Boolean(logo) };
}

export type LoginPageView = {
  org: { slug: string; name: string; logoUrl: string | null } & LegalLinks;
  settings: LoginPageSettings;
  /** 0: nothing saved yet, the defaults are shown. */
  version: number;
  imageUrl: string | null;
  imageDarkUrl: string | null;
  /** The page's own logo; null: the organization's logo is used. */
  logoUrl: string | null;
  linkBase: string;
  updatedAt: number | null;
  updatedBy: string | null;
};

export async function getLoginPage(org: string, email: string): Promise<LoginPageView> {
  const owner = await manageable(org, email);
  const page = await loginPages().findOne({ _id: org }, { projection: WITHOUT_IMAGES });
  const file = (kind: ImageKind) => (page?.[kind] ? `/api/platform/orgs/${org}/login-page/${IMAGE_PATH[kind]}?v=${stamp(page)}` : null);
  return {
    org: { slug: org, name: owner.name, logoUrl: owner.hasLogo ? `/api/platform/orgs/${org}/logo?v=${owner.version}` : null, ...legalLinksOf(owner) },
    settings: page
      ? {
        enabled: page.enabled, slug: page.slug ?? '', heading: page.heading, text: page.text, imageAlt: page.imageAlt, imageSide: page.imageSide,
        panelTitle: page.panelTitle ?? '', panelText: page.panelText ?? '', brandColor: page.brandColor, support: page.support, showSignUp: page.showSignUp,
      }
      : DEFAULT_SETTINGS,
    version: page?.version ?? 0, imageUrl: file('image'), imageDarkUrl: file('imageDark'), logoUrl: file('logo'), linkBase: loginLinkBase(),
    updatedAt: page?.updatedAt.getTime() ?? null, updatedBy: page?.updatedBy ?? null,
  };
}

/** Why this link cannot be used by the organization, or null when it is free (or already its own). */
async function linkProblem(slug: string, org: string): Promise<string | null> {
  if (portalIds().includes(slug)) return 'This word is reserved. Choose another';
  if (await loginPages().countDocuments({ slug, _id: { $ne: org } }, { limit: 1 })) return 'This link is already used. Choose another';
  // Another organization's address: whoever opens the link would expect that organization.
  if (slug !== org && (await orgs().countDocuments({ _id: slug }, { limit: 1 }))) return 'This link is already used. Choose another';
  return null;
}

/** Checks a link while it is typed. Without one, proposes a free link (never the current one) from the organization's name. */
export async function linkState(org: string, wanted: string | null, email: string): Promise<{ slug: string; available: boolean; message: string | null }> {
  const owner = await manageable(org, email);
  if (wanted !== null) {
    const parsed = linkSlugSchema.safeParse(wanted);
    if (!parsed.success) return { slug: wanted, available: false, message: parsed.error.issues[0]?.message ?? 'Choose another link' };
    const problem = await linkProblem(parsed.data, org);
    return { slug: parsed.data, available: problem === null, message: problem };
  }
  const current = (await loginPages().findOne({ _id: org }, { projection: { slug: 1 } }))?.slug;
  for (let attempt = 1; attempt <= 50; attempt++) {
    const slug = linkFromName(owner.name, attempt);
    if (slug !== current && (await linkProblem(slug, org)) === null) return { slug, available: true, message: null };
  }
  throw new HttpError(409, 'Could not find a free link from the name. Type one instead.');
}

export async function saveLoginPage(org: string, body: unknown, actor: string): Promise<LoginPageView> {
  await manageable(org, actor);
  const { version, image, imageDark, logo, slug, ...input } = parseInput(loginPageSaveSchema, body);
  if (slug) {
    const problem = await linkProblem(slug, org);
    if (problem) throw new HttpError(409, `slug: ${problem}`);
  }
  await writePage(org, version, { ...input, slug: slug || null, ...readImages({ image, imageDark, logo }), updatedBy: actor });
  return getLoginPage(org, actor);
}

/** Back to the standard login page: the texts, images and the link are removed, and the link is free again. */
export async function resetLoginPage(org: string, actor: string): Promise<LoginPageView> {
  await manageable(org, actor);
  await loginPages().deleteOne({ _id: org });
  await portalLooks().deleteMany({ org });
  return getLoginPage(org, actor);
}

/** A saved image, for the setup page (also while the page is switched off). */
export async function loginPageImage(org: string, kind: ImageKind, email: string): Promise<Served> {
  await manageable(org, email);
  const image = (await loginPages().findOne({ _id: org }, { projection: { [kind]: 1 } }))?.[kind];
  if (!image) throw new HttpError(404, 'No image');
  return served(image);
}

// ── For visitors ─────────────────────────────────────────────────────────────────────────────────────────────────────

/** A switched-on page of an active organization. */
async function live(slug: string, projection: Record<string, 0 | 1>): Promise<{ page: LoginPageDoc; org: OrgDoc }> {
  const page = await loginPages().findOne({ slug, enabled: true }, { projection });
  const org = page && (await orgs().findOne({ _id: page._id, status: 'active' }, { projection: { 'logo.data': 0 } }));
  if (!page || !org) throw notFound();
  return { page, org };
}

export async function publicLoginPage(slug: string, ip: string, portal: string | null = null): Promise<PublicLoginPage> {
  visitorLimit(ip);
  const { page, org } = await live(slug, WITHOUT_IMAGES);
  const base = `/api/login-pages/${slug}`;
  const look: PublicLoginPage = {
    name: org.name, heading: page.heading, text: page.text,
    imageUrl: page.image ? `${base}/image?v=${stamp(page)}` : null, imageDarkUrl: page.imageDark ? `${base}/image-dark?v=${stamp(page)}` : null,
    imageAlt: page.imageAlt, imageSide: page.imageSide, panelTitle: page.panelTitle ?? '', panelText: page.panelText ?? '',
    brandColor: page.brandColor,
    logoUrl: page.logo || org.logo ? `${base}/logo?v=${stamp(page)}.${org.version}` : null,
    support: page.support, showSignUp: page.showSignUp, ...legalLinksOf(org),
  };
  return portal ? withPortalLook(look, org._id, portal, base) : look;
}

export async function publicPortalLookImage(slug: string, portal: string, ip: string): Promise<Served> {
  visitorLimit(ip);
  return publicPortalImage((await live(slug, { _id: 1 })).page, portal);
}

export async function publicLoginPageImage(slug: string, kind: ImageKind, ip: string): Promise<Served> {
  visitorLimit(ip);
  const { page, org } = await live(slug, { [kind]: 1 });
  const image = page[kind] ?? (kind === 'logo' ? (await orgs().findOne({ _id: org._id }, { projection: { logo: 1 } }))?.logo : null);
  if (!image) throw notFound();
  return served(image);
}

export type LoginAccess = { member: true; org: string } | { member: false; name: string; partner: boolean };

/** Where a signed-in person goes from /login/<slug>: the organization, its partners to theirs, or nowhere, with nothing changed. */
export async function loginAccess(slug: string, email: string): Promise<LoginAccess> {
  const { org } = await live(slug, { _id: 1 });
  if (isPlatformAdmin(email) || (await isMember(email, org._id))) return { member: true, org: org._id };
  return { member: false, name: org.name, partner: (await partnerOrgs(email)).some((p) => p.org === org._id) };
}
