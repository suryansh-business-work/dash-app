/** API routes of the platform: organizations, members, the catalog, and the signed-in person's organizations. */
import type { Context } from '../routes.ts';
import { HANDLED } from '../routes.ts';
import { clientIp, requireUser } from '../auth.ts';
import { appUrl, catalog } from './catalog.ts';
import { eventsStatus } from './events.ts';
import {
  createOrg, deleteOrg, getOrg, isMember, isPlatformAdmin, listOrgs, logo, myOrgs, removeLogo, removeMember, requirePlatformAdmin, setLogo, updateOrg, upsertMember,
} from './tenants.ts';
import { z } from 'zod';
import { HttpError, parseInput } from '../validate.ts';
import { growth } from './growth.ts';
import { listOrgHistory } from './orgHistory.ts';
import { getOrgProfile, saveOrgProfile } from './orgProfile.ts';
import { assignPlan, createPlan, deletePlan, listPlans, updatePlan } from './plans.ts';
import { cancelPayment, getBilling, hearPayment, managePayment, startCheckout } from './billing.ts';
import { companyRules, confirmCompany, readCompanySettings, resendCompanyCode, saveCompanySettings, startCompany } from './companySignUp.ts';
import { sendImage } from './imageFile.ts';
import { getLoginPage, linkState, loginAccess, loginPageImage, publicLoginPage, publicLoginPageImage, publicPortalLookImage, resetLoginPage, saveLoginPage } from './loginPages.ts';
import { getPortalLook, listPortalLooks, portalLookImage, resetPortalLook, saveFromPortals, savePortalLook } from './portalLooks.ts';
import { kindOf } from './loginPageStore.ts';
import { getStandardPage, publicStandardPage, publicStandardPageImage, resetStandardPage, saveStandardPage, standardPageImage } from './standardLoginPage.ts';
import { accessSchema, grantAccess } from './access.ts';
import { answerRequest, createRequest, listRequests, requestSummary } from './requests.ts';
import { addSuperAdmin, listSuperAdmins, removeSuperAdmin, resendSuperAdmin } from './superAdmins.ts';

type Route = { method: string; pattern: RegExp; handler: (c: Context) => Promise<unknown>; public?: boolean; member?: boolean; signed?: boolean };
const SLUG = '([a-z0-9][a-z0-9-]{0,38}[a-z0-9])';
/** The address of an organization's own login page (/login/<link>). */
const LINK = '([a-z0-9-]{3,40})';
const PORTAL = '([a-z0-9-]{1,40})';
const ID = '([0-9a-f]{24})';

/** The signed-in platform admin's email (403 for everyone else). */
async function admin(c: Context): Promise<string> {
  const user = await requireUser(c.req);
  requirePlatformAdmin(user.email);
  return user.email;
}

/** The signed-in person, when they are in this organization (in any, without one) or a platform admin. */
async function inside(c: Context, org?: string): Promise<boolean> {
  const { email } = await requireUser(c.req);
  return isPlatformAdmin(email) || isMember(email, org);
}

/** An answer without anything personal in it, kept for a minute by browsers and proxies. */
function sendPublic(c: Context, body: unknown): void {
  c.res.writeHead(200, { 'content-type': 'application/json', 'cache-control': 'public, max-age=60', 'x-content-type-options': 'nosniff', 'referrer-policy': 'no-referrer' });
  c.res.end(JSON.stringify(body));
}

export const platformRoutes: Route[] = [
  {
    method: 'GET', pattern: /^\/api\/platform\/catalog$/, member: true, handler: async (context) => {
      if (!(await inside(context))) throw new HttpError(403, 'Only people of an organization can see this');
      const c = catalog();
      return { ...c, superadmin: { ...c.superadmin }, apps: c.apps.map((a) => ({ ...a, url: appUrl(a.id) })), events: eventsStatus() };
    },
  },
  { method: 'GET', pattern: /^\/api\/platform\/me$/, member: true, handler: async ({ req }) => myOrgs((await requireUser(req)).email) },
  { method: 'GET', pattern: /^\/api\/platform\/orgs$/, handler: async (c) => { await admin(c); return listOrgs(); } },
  {
    // With `admin: { name, email, role, sendEmail }`, the organization is created with its owner or admin, who gets
    // an account and the login details by email. The admin part is checked before anything is created.
    method: 'POST', pattern: /^\/api\/platform\/orgs$/, handler: async (c) => {
      const actor = await admin(c);
      const person = (c.body as { admin?: unknown } | null)?.admin;
      if (person !== undefined && person !== null) parseInput(z.object({ admin: accessSchema }), { admin: person });
      const org = await createOrg(c.body, actor);
      return person ? { ...org, access: await grantAccess(org.slug, person, actor) } : org;
    },
  },
  {
    method: 'POST', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/access$`),
    handler: async (c) => grantAccess(c.params[0] ?? '', c.body, await admin(c)),
  },
  { method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}$`), handler: async (c) => { await admin(c); return getOrg(c.params[0] ?? ''); } },
  { method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/history$`), handler: async (c) => { await admin(c); return listOrgHistory(c.params[0] ?? ''); } },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}$`), handler: async (c) => updateOrg(c.params[0] ?? '', c.body, await admin(c)) },
  { method: 'DELETE', pattern: new RegExp(`^/api/platform/orgs/${SLUG}$`), handler: async (c) => deleteOrg(c.params[0] ?? '', c.body ?? {}, await admin(c)) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/logo$`), handler: async (c) => setLogo(c.params[0] ?? '', c.body, await admin(c)) },
  { method: 'DELETE', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/logo$`), handler: async (c) => removeLogo(c.params[0] ?? '', await admin(c)) },
  {
    method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/logo$`), member: true, handler: async (c) => {
      const org = c.params[0] ?? '';
      const image = (await inside(c, org)) ? await logo(org) : null;
      if (!image) throw new HttpError(404, 'No logo');
      sendImage(c.res, image, 'private, max-age=86400');
      return HANDLED;
    },
  },

  // Its legal name, tax and address (orgProfile.ts): its owners and admins, and platform admins. Checked there.
  { method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/profile$`), member: true, handler: async (c) => getOrgProfile(c.params[0] ?? '', (await requireUser(c.req)).email) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/profile$`), member: true, handler: async (c) => saveOrgProfile(c.params[0] ?? '', c.body, (await requireUser(c.req)).email) },

  // Plans (plans.ts): super-admins make them and give them; an organization's owners and admins see their own.
  { method: 'GET', pattern: /^\/api\/platform\/plans$/, handler: async (c) => { await admin(c); return listPlans(); } },
  { method: 'POST', pattern: /^\/api\/platform\/plans$/, handler: async (c) => createPlan(c.body, await admin(c)) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/plans/${ID}$`), handler: async (c) => updatePlan(c.params[0] ?? '', c.body, await admin(c)) },
  { method: 'DELETE', pattern: new RegExp(`^/api/platform/plans/${ID}$`), handler: async (c) => { await admin(c); return deletePlan(c.params[0] ?? ''); } },
  { method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/plan$`), member: true, handler: async (c) => getBilling(c.params[0] ?? '', (await requireUser(c.req)).email) },
  // Paying it online (billing.ts). Its owners and admins; checked there.
  { method: 'POST', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/plan/checkout$`), member: true, handler: async (c) => startCheckout(c.params[0] ?? '', c.body, (await requireUser(c.req)).email) },
  { method: 'POST', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/plan/manage$`), member: true, handler: async (c) => managePayment(c.params[0] ?? '', (await requireUser(c.req)).email) },
  { method: 'POST', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/plan/cancel$`), member: true, handler: async (c) => cancelPayment(c.params[0] ?? '', (await requireUser(c.req)).email) },
  { method: 'POST', pattern: /^\/api\/pay\/(stripe|razorpay)$/, public: true, signed: true, handler: async (c) => hearPayment(c.params[0] ?? '', c.body as Buffer, c.req.headers) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/plan$`), handler: async (c) => { const actor = await admin(c); await assignPlan(c.params[0] ?? '', c.body, actor); return getBilling(c.params[0] ?? '', actor); } },

  // How the platform grows (growth.ts).
  { method: 'GET', pattern: /^\/api\/platform\/growth$/, handler: async (c) => { await admin(c); return growth(); } },

  // A company signs itself up (companySignUp.ts): closed until a super-admin opens it.
  { method: 'GET', pattern: /^\/api\/platform\/company-sign-up$/, handler: async (c) => { await admin(c); return readCompanySettings(); } },
  { method: 'PUT', pattern: /^\/api\/platform\/company-sign-up$/, handler: async (c) => saveCompanySettings(c.body, await admin(c)) },
  { method: 'GET', pattern: /^\/api\/auth\/company$/, public: true, handler: async () => companyRules() },
  { method: 'POST', pattern: /^\/api\/auth\/company$/, public: true, handler: async (c) => startCompany(c.req, c.body) },
  { method: 'POST', pattern: /^\/api\/auth\/company\/send$/, public: true, handler: async (c) => resendCompanyCode(c.req, c.body) },
  { method: 'POST', pattern: /^\/api\/auth\/company\/confirm$/, public: true, handler: async (c) => confirmCompany(c.req, c.res, c.body) },

  // An organization's own login page (loginPages.ts): its owners and admins, and platform admins. Checked there.
  { method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page$`), member: true, handler: async (c) => getLoginPage(c.params[0] ?? '', (await requireUser(c.req)).email) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page$`), member: true, handler: async (c) => saveLoginPage(c.params[0] ?? '', c.body, (await requireUser(c.req)).email) },
  { method: 'DELETE', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page$`), member: true, handler: async (c) => resetLoginPage(c.params[0] ?? '', (await requireUser(c.req)).email) },
  {
    method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/link$`), member: true,
    handler: async (c) => linkState(c.params[0] ?? '', c.url.searchParams.get('slug'), (await requireUser(c.req)).email),
  },
  {
    method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/(image|image-dark|logo)$`), member: true, handler: async (c) => {
      const image = await loginPageImage(c.params[0] ?? '', kindOf(c.params[1]), (await requireUser(c.req)).email);
      sendImage(c.res, image, 'private, max-age=3600');
      return HANDLED;
    },
  },
  // What one portal shows differently on that page (portalLooks.ts).
  { method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/portals$`), member: true, handler: async (c) => listPortalLooks(c.params[0] ?? '', (await requireUser(c.req)).email) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/portals$`), member: true, handler: async (c) => saveFromPortals(c.params[0] ?? '', c.body, (await requireUser(c.req)).email) },
  { method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/portals/${PORTAL}$`), member: true, handler: async (c) => getPortalLook(c.params[0] ?? '', c.params[1] ?? '', (await requireUser(c.req)).email) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/portals/${PORTAL}$`), member: true, handler: async (c) => savePortalLook(c.params[0] ?? '', c.params[1] ?? '', c.body, (await requireUser(c.req)).email) },
  { method: 'DELETE', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/portals/${PORTAL}$`), member: true, handler: async (c) => resetPortalLook(c.params[0] ?? '', c.params[1] ?? '', (await requireUser(c.req)).email) },
  {
    method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/login-page/portals/${PORTAL}/image$`), member: true, handler: async (c) => {
      sendImage(c.res, await portalLookImage(c.params[0] ?? '', c.params[1] ?? '', (await requireUser(c.req)).email), 'private, max-age=3600');
      return HANDLED;
    },
  },
  // What /login/<link> shows before anyone is signed in. Public, rate limited, cached for a minute.
  {
    method: 'GET', pattern: new RegExp(`^/api/login-pages/${LINK}$`), public: true, handler: async (c) => {
      sendPublic(c, await publicLoginPage(c.params[0] ?? '', clientIp(c.req), c.url.searchParams.get('portal')));
      return HANDLED;
    },
  },
  {
    method: 'GET', pattern: new RegExp(`^/api/login-pages/${LINK}/portal-image/${PORTAL}$`), public: true, handler: async (c) => {
      sendImage(c.res, await publicPortalLookImage(c.params[0] ?? '', c.params[1] ?? '', clientIp(c.req)), 'public, max-age=3600');
      return HANDLED;
    },
  },
  {
    method: 'GET', pattern: new RegExp(`^/api/login-pages/${LINK}/(image|image-dark|logo)$`), public: true, handler: async (c) => {
      const image = await publicLoginPageImage(c.params[0] ?? '', kindOf(c.params[1]), clientIp(c.req));
      sendImage(c.res, image, 'public, max-age=3600');
      return HANDLED;
    },
  },
  // The standard login page (standardLoginPage.ts): super-admins set its picture and words, everyone sees them.
  { method: 'GET', pattern: /^\/api\/platform\/login-page$/, handler: async (c) => { await admin(c); return getStandardPage(); } },
  { method: 'PUT', pattern: /^\/api\/platform\/login-page$/, handler: async (c) => saveStandardPage(c.body, await admin(c)) },
  { method: 'DELETE', pattern: /^\/api\/platform\/login-page$/, handler: async (c) => { await admin(c); return resetStandardPage(); } },
  {
    method: 'GET', pattern: /^\/api\/platform\/login-page\/(image|image-dark)$/, handler: async (c) => {
      await admin(c);
      sendImage(c.res, await standardPageImage(kindOf(c.params[0])), 'private, max-age=3600');
      return HANDLED;
    },
  },
  { method: 'GET', pattern: /^\/api\/login-page$/, public: true, handler: async (c) => { sendPublic(c, await publicStandardPage(clientIp(c.req))); return HANDLED; } },
  {
    method: 'GET', pattern: /^\/api\/login-page\/(image|image-dark)$/, public: true, handler: async (c) => {
      sendImage(c.res, await publicStandardPageImage(kindOf(c.params[0]), clientIp(c.req)), 'public, max-age=3600');
      return HANDLED;
    },
  },
  // After signing in through that page: does this person belong to the organization?
  { method: 'GET', pattern: new RegExp(`^/api/login-pages/${LINK}/access$`), member: true, handler: async (c) => loginAccess(c.params[0] ?? '', (await requireUser(c.req)).email) },
  { method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/members$`), handler: async (c) => upsertMember(c.params[0] ?? '', c.body, await admin(c)) },
  {
    method: 'DELETE', pattern: new RegExp(`^/api/platform/orgs/${SLUG}/members/([^/]{3,254})$`),
    handler: async (c) => removeMember(c.params[0] ?? '', decodeURIComponent(c.params[1] ?? ''), await admin(c)),
  },

  // Integration requests from every organization (requests.ts).
  { method: 'GET', pattern: /^\/api\/platform\/integration-requests$/, handler: async (c) => { await admin(c); return listRequests(); } },
  { method: 'GET', pattern: /^\/api\/platform\/integration-requests\/summary$/, handler: async (c) => { await admin(c); return requestSummary(); } },
  { method: 'POST', pattern: /^\/api\/platform\/integration-requests$/, handler: async (c) => createRequest(c.body, await admin(c)) },
  {
    method: 'PUT', pattern: /^\/api\/platform\/integration-requests\/([^/]{1,250})$/,
    handler: async (c) => answerRequest(decodeURIComponent(c.params[0] ?? ''), c.body, await admin(c)),
  },

  // Super-admins (superAdmins.ts): one role, one set of data. Any super-admin manages the list.
  { method: 'GET', pattern: /^\/api\/platform\/super-admins$/, handler: async (c) => { await admin(c); return listSuperAdmins(); } },
  { method: 'POST', pattern: /^\/api\/platform\/super-admins$/, handler: async (c) => addSuperAdmin(c.body, await admin(c)) },
  {
    method: 'POST', pattern: /^\/api\/platform\/super-admins\/([^/]{3,254})\/resend$/,
    handler: async (c) => { await admin(c); return resendSuperAdmin(decodeURIComponent(c.params[0] ?? ''), c.body); },
  },
  {
    method: 'DELETE', pattern: /^\/api\/platform\/super-admins\/([^/]{3,254})$/,
    handler: async (c) => removeSuperAdmin(decodeURIComponent(c.params[0] ?? ''), await admin(c)),
  },
];
