/**
 * The sign-in pages as HTML: Vite (already here for the build) loads the real components and React renders them to a
 * string, so no browser or test framework is needed. What needs clicks is covered by the server tests and by hand.
 */
import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';
import { createElement as h, type ComponentType } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { StaticRouter } from 'react-router-dom';
import { createServer, type ViteDevServer } from 'vite';
import { PORTAL_DIR } from '../server/config.ts';
import { DEFAULT_SETTINGS, type PublicLoginPage } from '../server/platform/loginPageSchemas.ts';
import { previewOf, toForm } from './components/platform/loginPage/previewOf.ts';

type Module = Record<string, ComponentType<any>>;
let vite: ViteDevServer;
let html: (file: string, name: string, props?: object, url?: string) => Promise<string>;

before(async () => {
  // AuthShell asks where it runs; everything else that needs a browser happens after the first render.
  Object.assign(globalThis, { window: { location: { hostname: 'app.example.com' } } });
  vite = await createServer({
    root: PORTAL_DIR, configFile: false, appType: 'custom', logLevel: 'error', cacheDir: 'node_modules/.vite-test', optimizeDeps: { noDiscovery: true },
    server: { middlewareMode: true, hmr: false, watch: null, ws: false },
  });
  const load = async (file: string) => (await vite.ssrLoadModule(file)) as Module;
  const { AuthProvider } = await load('/src/auth.tsx');
  html = async (file, name, props = {}, url = '/signin') => {
    const Page = (await load(file))[name];
    assert.ok(Page && AuthProvider);
    return renderToStaticMarkup(h(StaticRouter, { location: url }, h(AuthProvider, null, h(Page, props)))).replace(/<style[^>]*>.*?<\/style>/gs, '');
  };
});

after(() => vite.close());

const PAGE: PublicLoginPage = {
  name: 'Acme', heading: 'Welcome <b>back</b>', text: 'Use your work email.', imageUrl: '/api/login-pages/acme/image?v=1', imageDarkUrl: null, imageAlt: 'Our workshop', imageSide: 'left',
  panelTitle: 'Made by <i>hand</i>', panelText: 'Since 1990.',
  brandColor: '#ffd400', logoUrl: '/api/login-pages/acme/logo?v=1.1', support: 'mailto:help@acme.com', showSignUp: true,
  termsUrl: 'https://acme.com/terms', privacyUrl: 'https://acme.com/privacy?a=1&b=2',
};

/** Every input has a label of its own, and what describes it exists. */
function assertLabelled(page: string): void {
  const inputs = [...page.matchAll(/<input[^>]*>/g)].map((m) => m[0]);
  assert.ok(inputs.length > 0);
  for (const input of inputs) {
    const id = /\bid="([^"]+)"/.exec(input)?.[1];
    assert.ok(id && page.includes(`for="${id}"`), input);
    const help = /aria-describedby="([^"]+)"/.exec(input)?.[1];
    if (help) assert.ok(page.includes(`id="${help}"`), input);
  }
}

test('the standard sign-in page is labelled, fills in from a password manager and keeps the return address', async () => {
  const page = await html('/src/pages/SignIn.tsx', 'SignInPage', {}, '/signin?next=%2Fsso%3Freturn%3Dx');
  assertLabelled(page);
  assert.match(page, /<main/);
  assert.match(page, /<h1[^>]*>Sign in<\/h1>/);
  assert.match(page, /autoComplete="username"/i);
  assert.match(page, /autoComplete="current-password"/i);
  assert.match(page, /aria-label="Show password"/);
  assert.match(page, /href="\/signup\?next=%2Fsso%3Freturn%3Dx"/);
  assert.match(page, /href="\/forgot-password"[^>]*>Forgot password\?</);
  assert.match(page, /Need help\? Ask the administrator who invited you/);
});

test('the sign-up page asks for a new password and links back with the return address', async () => {
  const page = await html('/src/pages/SignUp.tsx', 'SignUpPage', {}, '/signup?next=%2Fprofile');
  assertLabelled(page);
  assert.match(page, /autoComplete="new-password"/i);
  assert.match(page, /At least 8 characters/);
  assert.match(page, /href="\/signin\?next=%2Fprofile"/);
});

test("an organization's page shows its texts (as text), image, logo, contact and a link of its own", async () => {
  const page = await html('/src/pages/SignIn.tsx', 'SignInPage', { base: '/login/acme', page: PAGE });
  assertLabelled(page);
  assert.match(page, /Welcome &lt;b&gt;back&lt;\/b&gt;/);
  assert.match(page, /src="\/api\/login-pages\/acme\/image\?v=1" alt="Our workshop"/);
  assert.match(page, /src="\/api\/login-pages\/acme\/logo\?v=1\.1" alt="Acme"/);
  assert.match(page, /href="mailto:help@acme\.com"/);
  assert.match(page, /href="\/login\/acme\/signup"/);
  assert.match(page, /<nav[^>]*aria-label="Legal"/);
  assert.match(page, /href="https:\/\/acme\.com\/terms"[^>]*>Terms</);
  assert.match(page, /href="https:\/\/acme\.com\/privacy\?a=1&amp;b=2"[^>]*>Privacy</);
  assert.match(page, /href="\/login\/acme\/forgot"/);
  assert.match(page, /Made by &lt;i&gt;hand&lt;\/i&gt;.*Since 1990\./s, 'the words on the panel');
  const signUp = await html('/src/pages/SignUp.tsx', 'SignUpPage', { base: '/login/acme', page: PAGE });
  assert.match(signUp, /href="\/login\/acme"/);
});

test('without its own texts and pictures the page names the organization, and can hide sign-up', async () => {
  const page = await html('/src/pages/SignIn.tsx', 'SignInPage', { base: '/login/acme', page: { ...PAGE, heading: '', text: '', imageUrl: null, logoUrl: null, support: '', showSignUp: false, termsUrl: '', privacyUrl: '' } });
  assert.doesNotMatch(page, /aria-label="Legal"|Terms|Privacy/);
  assert.match(page, /<h1[^>]*>Sign in to Acme<\/h1>/);
  assert.doesNotMatch(page, /<img|Create an account/);
  assert.match(page, /Need help\? Ask an administrator of Acme/);
});

test('the picture follows the theme: the dark one in dark mode, the light one when there is no dark one', async () => {
  const { ThemeProvider, createTheme } = await import('@mui/material');
  const picture = async (mode: 'light' | 'dark', change: Partial<PublicLoginPage>) => {
    const { LoginFrame } = (await vite.ssrLoadModule('/src/components/login/LoginFrame.tsx')) as Module;
    assert.ok(LoginFrame);
    const frame = h(LoginFrame, { look: { ...PAGE, logoUrl: null, ...change }, title: 'Sign in' });
    return /<img[^>]*src="([^"]+)"/.exec(renderToStaticMarkup(h(ThemeProvider, { theme: createTheme({ palette: { mode } }), children: frame })))?.[1];
  };
  assert.equal(await picture('light', { imageUrl: '/day', imageDarkUrl: '/night' }), '/day');
  assert.equal(await picture('dark', { imageUrl: '/day', imageDarkUrl: '/night' }), '/night');
  assert.equal(await picture('dark', { imageUrl: '/day', imageDarkUrl: null }), '/day');
  assert.equal(await picture('light', { imageUrl: null, imageDarkUrl: '/night' }), undefined, 'a gradient, not the dark picture');
});

test('a forgotten password: the pages ask for an email, then for the new password, and know a link that is not complete', async () => {
  const ask = await html('/src/pages/ForgotPassword.tsx', 'ForgotPasswordPage', {}, '/forgot-password');
  assertLabelled(ask);
  assert.match(ask, /<h1[^>]*>Forgot your password\?<\/h1>/);
  assert.match(ask, /href="\/signin"/);
  const choose = await html('/src/pages/ResetPassword.tsx', 'ResetPasswordPage', { base: '/login/acme', page: PAGE }, `/login/acme/reset#token=${'a'.repeat(43)}`);
  assertLabelled(choose);
  assert.match(choose, /autoComplete="new-password"/i);
  assert.match(choose, /Made by &lt;i&gt;hand/, "in the organization's own frame");
  const broken = await html('/src/pages/ResetPassword.tsx', 'ResetPasswordPage', { base: '/login/acme', page: PAGE }, '/login/acme/reset');
  assert.doesNotMatch(broken, /<input/);
  assert.match(broken, /href="\/login\/acme\/forgot"/);
});

test('the second step asks for one code at a time and offers the other ways', async () => {
  const step = { challenge: 'x', methods: ['app', 'message', 'recovery'], channel: { id: 'email', to: 'a••••@acme.com' } };
  const page = await html('/src/components/login/SecondStepForm.tsx', 'SecondStepForm', { step, color: '#ffd400' });
  assertLabelled(page);
  assert.match(page, /Code from your authenticator app/);
  assert.match(page, /autoComplete="one-time-code"/i);
  assert.match(page, /inputMode="numeric"/i);
  assert.match(page, /Send me a code.*Use a recovery code.*Back to the password/s);
  const message = await html('/src/components/login/SecondStepForm.tsx', 'SecondStepForm', { step: { ...step, methods: ['message'] } });
  assert.match(message, /Send a code to a••••@acme\.com/);
  assert.doesNotMatch(message, /authenticator|recovery/);
});

test('the QR code is a picture with a name, dark on white', async () => {
  const page = await html('/src/components/security/QrPicture.tsx', 'QrPicture', { text: 'otpauth://totp/DashApp:asha@acme.com?secret=ABC' });
  assert.match(page, /<svg[^>]*viewBox="0 0 49 49"[^>]*role="img"[^>]*aria-label="QR code for your authenticator app"/);
  assert.match(page, /<path d="M4 4h1v1h-1zM5 4h1/);
});

test('the page for a missing second step says who asks for it, and lets people leave', async () => {
  const page = await html('/src/pages/AccountSetup.tsx', 'AccountSetupPage', { setup: { rule: 'app', orgs: ['Acme', 'Globex'] } }, '/?next=%2Fsso');
  assert.match(page, /<h1[^>]*>Make your account safer<\/h1>/);
  assert.match(page, /Acme, Globex ask everyone for an authenticator app/);
  assert.match(page, /Sign out/);
});

test('the preview follows the form, with what is not valid yet left out', () => {
  const view = { org: { slug: 'acme', name: 'Acme', logoUrl: '/org-logo', termsUrl: 'https://acme.com/terms', privacyUrl: '' }, settings: { ...DEFAULT_SETTINGS, support: 'mailto:old@acme.com' }, imageUrl: '/saved', imageDarkUrl: null, logoUrl: '/own-logo' };
  const values = toForm(view.settings);
  assert.equal(values.support, 'old@acme.com', 'people edit an address, not a mailto: link');
  const same = previewOf(view, values, {});
  assert.equal(same.imageUrl, '/saved');
  assert.equal(same.logoUrl, '/own-logo');
  assert.equal(same.support, 'mailto:old@acme.com');
  const changed = previewOf(view, { ...values, heading: ' Hi ', brandColor: '#FFD400' }, { image: { url: 'data:new' }, logo: null });
  assert.equal(changed.heading, 'Hi');
  assert.equal(changed.brandColor, '#ffd400');
  assert.equal(changed.imageUrl, 'data:new');
  assert.equal(changed.logoUrl, '/org-logo', "removing the page's logo goes back to the organization's");
  const halfTyped = previewOf(view, { ...values, brandColor: '#12', support: 'help@' }, { image: null });
  assert.equal(halfTyped.brandColor, DEFAULT_SETTINGS.brandColor);
  assert.equal(halfTyped.support, '');
  assert.equal(halfTyped.imageUrl, null);
});
