/** API routes of a person's own account, of what an organization asks of accounts, and of the rules for all of them. */
import { clientIp, requireUser, requireUserDoc } from '../auth.ts';
import { HANDLED, type Route } from '../routes.ts';
import { changeEmail, confirmContact, removePhone, startContact } from './contact.ts';
import { askDeletion, cancelDeletion, listDeletions } from './deletion.ts';
import { readCompanySettings } from '../platform/companySignUp.ts';
import { finishGoogle, googleCallback, googleReady, startGoogle } from './google.ts';
import { getOrgSecurity, resetAny, resetInOrg, saveOrgSecurity } from './orgSecurity.ts';
import { agree, readPolicy, savePolicy, signUpRules } from './policy.ts';
import { exportMyData, getPrivacy } from './privacy.ts';
import { listDevices, signOutDevice, signOutEverywhere, signOutOthers } from './sessions.ts';
import { finishSignIn, issueAppToken, sendSignInCode, signIn } from './signIn.ts';
import { confirmSignUp, resendSignUpCode, signUp } from './signUp.ts';
import { confirmApp, confirmMessage, getTwoFactor, renewRecovery, sendConfirmCode, startApp, startMessage, turnOff } from './twoFactor.ts';

const ORG = '([a-z0-9][a-z0-9-]{0,38}[a-z0-9])';
/** Open to every signed-in person; `setup` ones also while their organization waits for their second step. */
const own = { member: true, setup: true } as const;

export const accountRoutes: Route[] = [
  { method: 'POST', pattern: /^\/api\/auth\/signin$/, public: true, handler: async ({ req, res, body }) => signIn(req, res, body) },
  { method: 'POST', pattern: /^\/api\/auth\/two-factor$/, public: true, handler: async ({ req, res, body }) => finishSignIn(req, res, body) },
  { method: 'POST', pattern: /^\/api\/auth\/two-factor\/send$/, public: true, handler: async ({ body }) => sendSignInCode(body) },
  { method: 'POST', pattern: /^\/api\/auth\/token$/, public: true, handler: async ({ req, body }) => issueAppToken(req, body) },
  { method: 'POST', pattern: /^\/api\/auth\/signup$/, public: true, handler: async ({ req, res, body }) => signUp(req, res, body) },
  { method: 'POST', pattern: /^\/api\/auth\/signup\/send$/, public: true, handler: async ({ req, body }) => resendSignUpCode(req, body) },
  { method: 'POST', pattern: /^\/api\/auth\/signup\/confirm$/, public: true, handler: async ({ req, res, body }) => confirmSignUp(req, res, body) },
  // Which other ways in the pages can offer.
  { method: 'GET', pattern: /^\/api\/auth\/ways$/, public: true, handler: async () => ({ google: googleReady(), company: (await readCompanySettings()).open }) },
  { method: 'GET', pattern: /^\/api\/auth\/google$/, public: true, handler: async ({ req, res, url }) => { startGoogle(req, res, url); return HANDLED; } },
  { method: 'GET', pattern: /^\/api\/auth\/google\/callback$/, public: true, handler: async ({ req, res, url }) => { await googleCallback(req, res, url); return HANDLED; } },
  { method: 'POST', pattern: /^\/api\/auth\/google\/finish$/, public: true, handler: async ({ req, res }) => finishGoogle(req, res) },
  { method: 'GET', pattern: /^\/api\/auth\/signup-rules$/, public: true, handler: async () => signUpRules() },

  { ...own, method: 'GET', pattern: /^\/api\/profile\/two-factor$/, handler: async ({ req }) => getTwoFactor(req) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/two-factor\/app$/, handler: async ({ req, body }) => startApp(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/two-factor\/app\/confirm$/, handler: async ({ req, body }) => confirmApp(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/two-factor\/message$/, handler: async ({ req, body }) => startMessage(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/two-factor\/message\/confirm$/, handler: async ({ req, body }) => confirmMessage(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/two-factor\/(app|message)\/off$/, handler: async ({ req, params, body }) => turnOff(req, params[0] === 'app' ? 'app' : 'message', body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/two-factor\/recovery$/, handler: async ({ req, body }) => renewRecovery(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/confirm\/code$/, handler: async ({ req }) => sendConfirmCode(req) },

  { ...own, method: 'GET', pattern: /^\/api\/profile\/sessions$/, handler: async ({ req }) => listDevices(req) },
  { ...own, method: 'DELETE', pattern: /^\/api\/profile\/sessions\/([0-9a-f]{24})$/, handler: async ({ req, params }) => signOutDevice(req, params[0] ?? '') },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/sessions\/revoke-others$/, handler: async ({ req }) => signOutOthers(req) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/sessions\/revoke-all$/, handler: async ({ req }) => signOutEverywhere(req) },

  { ...own, method: 'PUT', pattern: /^\/api\/profile\/email$/, handler: async ({ req, body }) => changeEmail(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/contact\/start$/, handler: async ({ req, body }) => startContact(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/contact\/confirm$/, handler: async ({ req, res, body }) => confirmContact(req, res, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/phone\/remove$/, handler: async ({ req, body }) => removePhone(req, body) },

  { ...own, method: 'GET', pattern: /^\/api\/profile\/privacy$/, handler: async ({ req }) => getPrivacy(req) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/privacy\/agree$/, handler: async ({ req }) => agree(req, clientIp(req)) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/export$/, handler: async ({ req, body }) => exportMyData(req, body) },
  { ...own, method: 'POST', pattern: /^\/api\/profile\/deletion$/, handler: async ({ req, body }) => askDeletion(req, body) },
  { ...own, method: 'DELETE', pattern: /^\/api\/profile\/deletion$/, handler: async ({ req }) => cancelDeletion(req) },

  // An organization's owners and admins, and super-admins. Checked in orgSecurity.ts.
  { member: true, method: 'GET', pattern: new RegExp(`^/api/platform/orgs/${ORG}/security$`), handler: async ({ req, params }) => getOrgSecurity(params[0] ?? '', (await requireUser(req)).email) },
  { member: true, method: 'PUT', pattern: new RegExp(`^/api/platform/orgs/${ORG}/security$`), handler: async ({ req, params, body }) => saveOrgSecurity(params[0] ?? '', body, await requireUserDoc(req)) },
  { member: true, method: 'POST', pattern: new RegExp(`^/api/platform/orgs/${ORG}/security/reset$`), handler: async ({ req, params, body }) => resetInOrg(params[0] ?? '', req, body) },

  // Super-admins only.
  { method: 'GET', pattern: /^\/api\/platform\/accounts\/policy$/, handler: async () => readPolicy() },
  { method: 'PUT', pattern: /^\/api\/platform\/accounts\/policy$/, handler: async ({ req, body }) => savePolicy(body, (await requireUser(req)).email) },
  { method: 'GET', pattern: /^\/api\/platform\/accounts\/deletions$/, handler: async () => listDeletions() },
  { method: 'POST', pattern: /^\/api\/platform\/accounts\/reset-two-factor$/, handler: async ({ req, body }) => resetAny(req, body) },
];
