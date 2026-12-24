/** The account forms as people use them: what is wrong stands under its field, the first wrong one has the focus, and only a good form is sent. */
import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';
import { openBrowser, refused, type Browser } from './testBrowser.ts';

let b: Browser;
before(async () => { b = await openBrowser(); });
after(() => b.close());

const USER = { email: 'asha@acme.com', name: 'Asha', dob: '1990-01-31', phone: null, formats: { timeZone: '', dateFormat: '', timeFormat: '' } };
const VIEW = { app: null, message: null, recoveryLeft: 0, channels: [], required: { rule: 'off', orgs: [] } };
const noop = () => undefined;

test('signing in: wrong values, what the server answers, and the second step', async () => {
  await b.show('/src/pages/SignIn.tsx', 'SignInPage', {}, { answers: { 'POST /auth/signin': [
    refused('email: Use another address; password: Too old'), refused('Wrong email or password', 401), new Error('offline'), { twoFactor: { challenge: 'c1', methods: ['app', 'recovery'], channel: null } },
  ] } });
  await b.press('Sign in');
  await b.wrong({ Email: 'Enter a valid email address', Password: 'Enter your password' });
  await b.type('Email', ' Asha@Acme.com ');
  await b.press('Sign in');
  await b.wrong({ Password: 'Enter your password' });
  assert.deepEqual(b.sent, [], 'nothing was sent while something was wrong');
  await b.type('Password', 'secret');
  await b.press('Sign in');
  await b.sends('POST', '/auth/signin', { email: 'asha@acme.com', password: 'secret' });
  await b.wrong({ Email: 'Use another address', Password: 'Too old' });
  await b.press('Sign in');
  await b.page.findByText('Wrong email or password');
  await b.press('Sign in');
  await b.page.findByText('Could not reach the server. Check your connection and try again.');
  await b.press('Sign in');
  const CODE = 'Code from your authenticator app';
  await b.page.findByLabelText(CODE);
  await b.press('Sign in');
  await b.wrong({ [CODE]: 'Enter the code' });
  b.answer({ 'POST /auth/two-factor': refused('challenge: Start again') });
  await b.type(CODE, ' 123456 ');
  await b.press('Sign in');
  await b.sends('POST', '/auth/two-factor', { challenge: 'c1', method: 'app', code: '123456' });
  await b.page.findByText('challenge: Start again');
});

test('an account, a forgotten password and a new one', async () => {
  await b.show('/src/pages/SignUp.tsx', 'SignUpPage', {}, { answers: { 'GET /auth/signup-rules': { minAge: 0, termsUrl: '', privacyUrl: '' }, 'POST /auth/signup': refused('dob: You must be at least 18') } });
  await b.type('Password', 'short');
  await b.press('Create account');
  await b.wrong({ 'Full name': 'Enter your name', Email: 'Enter a valid email address', Password: 'Use at least 8 characters' });
  await b.type('Full name', ' Asha ');
  await b.type('Email', 'asha@acme.com');
  await b.type('Password', 'long enough');
  await b.press('Create account');
  await b.sends('POST', '/auth/signup', { name: 'Asha', email: 'asha@acme.com', password: 'long enough', dob: '' });
  await b.page.findByLabelText('Date of birth');
  await b.wrong({ 'Date of birth': 'You must be at least 18' });
  await b.type('Date of birth', '2999-01-01');
  await b.press('Create account');
  await b.wrong({ 'Date of birth': 'Enter a real date between 1900 and today' });

  await b.show('/src/pages/ForgotPassword.tsx', 'ForgotPasswordPage', { base: '/login/acme' }, { answers: { 'POST /auth/forgot': {} } });
  await b.type('Email', 'asha@');
  await b.press('Send the link');
  await b.wrong({ Email: 'Enter a valid email address' });
  await b.type('Email', 'asha@acme.com');
  await b.press('Send the link');
  await b.sends('POST', '/auth/forgot', { email: 'asha@acme.com', page: 'acme' });
  await b.page.findByText(/It works once, for 30 minutes/);

  await b.show('/src/pages/ResetPassword.tsx', 'ResetPasswordPage', {}, { url: '/reset-password#token=abc', answers: { 'POST /auth/reset': refused('password: Choose another') } });
  await b.press('Save the new password');
  await b.wrong({ 'New password': 'Use at least 8 characters' });
  await b.type('New password', 'long enough');
  await b.press('Save the new password');
  await b.sends('POST', '/auth/reset', { token: 'abc', password: 'long enough' });
  await b.wrong({ 'New password': 'Choose another' });
});

test('a partner signs up: the form, then the code from the email', async () => {
  const CODE = 'Code from the email';
  const step = { verify: { challenge: 'c1', sentTo: 'm••••@oven.com' } };
  await b.show('/src/pages/SignUp.tsx', 'SignUpPage', {}, { answers: {
    'GET /auth/signup-rules': { minAge: 0, termsUrl: '', privacyUrl: '' }, 'POST /auth/signup': step,
    'POST /auth/signup/confirm': [
      refused('code: The code is not right, or it was already used'), refused('This took too long or was already finished. Start again.'), new Error('offline'),
      refused('email: Sign-up on this portal is by invitation only', 403), refused('dob: Enter your date of birth'), { email: 'mira@oven.com' },
    ],
    'POST /auth/signup/send': [{ sentTo: 'm••••@oven.com' }, refused('Too many codes were sent. Try again in an hour.', 429), new Error('offline'), refused('email: Sign-up on this portal is by invitation only', 403)],
  } });
  await b.type('Full name', 'Mira');
  await b.type('Email', 'mira@oven.com');
  await b.type('Password', 'long enough');
  await b.press('Create account');
  await b.page.findByRole('heading', { name: 'Check your email' });
  assert.equal(b.page.getByRole('status').textContent, 'We sent a code to m••••@oven.com.');
  b.hasFocus(b.field(CODE));
  assert.equal(b.field(CODE).getAttribute('autocomplete'), 'one-time-code');
  const before = b.sent.length;
  await b.type(CODE, '12 34');
  await b.press('Create account');
  await b.wrong({ [CODE]: 'Enter the 6 digits' });
  assert.equal(b.sent.length, before, 'nothing was sent while something was wrong');
  await b.type(CODE, '123 456');
  await b.press('Create account');
  await b.sends('POST', '/auth/signup/confirm', { challenge: 'c1', code: '123456' });
  await b.wrong({ [CODE]: 'The code is not right, or it was already used' });
  await b.press('Create account');
  await b.page.findByText('This took too long or was already finished. Start again.');
  await b.press('Create account');
  await b.page.findByText('Could not reach the server. Check your connection and try again.');

  await b.press('Send another code');
  await b.sends('POST', '/auth/signup/send', { challenge: 'c1' });
  await b.page.findByText('We sent another code to m••••@oven.com. Only the newest one works.');
  await b.press('Send another code');
  await b.page.findByText('Too many codes were sent. Try again in an hour.');
  await b.press('Send another code');
  await b.page.findByText('Could not reach the server. Try again.');

  // What the server says about the form stands in the form, with all that was typed there.
  await b.press('Send another code');
  await b.page.findByRole('heading', { name: 'Create your account' });
  await b.wrong({ Email: 'Sign-up on this portal is by invitation only' });
  assert.deepEqual(['Full name', 'Email', 'Password'].map((label) => (b.field(label) as HTMLInputElement).value), ['Mira', 'mira@oven.com', 'long enough']);
  const again = async () => {
    await b.press('Create account');
    await b.page.findByLabelText(CODE);
    await b.type(CODE, '123456');
    await b.press('Create account');
  };
  await again();
  await b.wrong({ Email: 'Sign-up on this portal is by invitation only' });
  await again();
  await b.page.findByLabelText('Date of birth');
  await b.wrong({ 'Date of birth': 'Enter your date of birth' });
  await b.press('Create account');
  await b.page.findByLabelText(CODE);
  await b.press('Back to the form');
  assert.equal((b.field('Email') as HTMLInputElement).value, 'mira@oven.com');
  assert.equal(b.messageOf(b.field('Email')), '', 'going back is not a mistake');
  b.answer({ 'GET /auth/me': { user: USER, db: null } });
  await again();
  await b.sends('POST', '/auth/signup/confirm', { challenge: 'c1', code: '123456' });
});

test('the profile: email and password', async () => {
  await b.show('/src/components/profile/EmailForm.tsx', 'EmailForm', { user: USER, onSaved: noop }, { answers: { 'PUT /profile/email': [
    refused('currentPassword: This is not your password'), refused('Ask the organization first', 409), { ...USER, email: 'new@acme.com' },
  ] } });
  await b.press('Change email');
  await b.wrong({ 'New email': 'Enter a valid email address', 'Current password': 'Enter your current password' });
  await b.type('New email', 'New@acme.com');
  await b.type('Current password', 'x');
  await b.press('Change email');
  await b.sends('PUT', '/profile/email', { email: 'new@acme.com', currentPassword: 'x' });
  await b.wrong({ 'Current password': 'This is not your password' });
  await b.press('Change email');
  await b.page.findByText('Ask the organization first');
  await b.press('Change email');
  await b.page.findByText(/Your email is now new@acme\.com/);

  await b.show('/src/components/profile/PasswordForm.tsx', 'PasswordForm', {}, { answers: { 'PUT /profile/password': [refused('newPassword: Choose another'), refused('Busy', 503), { changed: true, signedOut: 1 }] } });
  assert.equal(b.messageOf(b.field('New password')), 'At least 8 characters.');
  await b.press('Change password');
  await b.wrong({ 'Current password': 'Enter your current password', 'New password': 'Use at least 8 characters' });
  await b.type('Current password', 'old');
  await b.type('New password', 'long enough');
  await b.press('Change password');
  await b.wrong({ 'New password': 'Choose another' });
  await b.press('Change password');
  await b.page.findByText('Busy');
  await b.press('Change password');
  await b.page.findByText('Password changed. 1 other session was signed out.');
});

test('the profile: personal details', async () => {
  await b.show('/src/components/profile/PersonalDetailsForm.tsx', 'PersonalDetailsForm', { user: USER, onSaved: noop }, { answers: { 'PUT /profile': [
    refused('dob: Enter a real date between 1900 and today'), refused('Busy', 503), { ...USER, name: 'Asha Rao' },
  ] } });
  await b.type('Full name', '  ');
  await b.press('Save details');
  await b.wrong({ 'Full name': 'Enter your name' });
  await b.type('Full name', 'Asha Rao');
  await b.press('Save details');
  await b.sends('PUT', '/profile', { name: 'Asha Rao', dob: '1990-01-31' });
  await b.page.findByText('Enter a real date between 1900 and today');
  const date = b.page.getByRole('group', { name: /Date of birth/ });
  await b.waitFor(() => assert.ok(date.contains(document.activeElement), 'the date has the focus'));
  await b.press('Save details');
  await b.page.findByText('Busy');
  await b.press('Save details');
  await b.page.findByText('Your details were saved.');
});

test('changes that ask for the password: a new phone number with its codes', async () => {
  const twoFactor = { ...VIEW, app: { since: 1 }, recoveryLeft: 2 };
  await b.show('/src/components/profile/ContactCard.tsx', 'ContactCard', { user: USER, onSaved: noop }, { answers: {
    'GET /profile/two-factor': twoFactor,
    'POST /profile/contact/start': [refused('currentPassword: This is not your password; value: This number is taken'), { kind: 'phone', challenge: 'c2', oldTo: 'a•@acme.com', newTo: '+91•' }],
    'POST /profile/contact/confirm': { ...USER, phone: '+919876543210' },
  } });
  await b.press('Add phone');
  await b.page.findByLabelText('New phone number');
  await b.press('Send the codes');
  await b.wrong({ 'New phone number': 'Use the international format, such as +919876543210', 'Current password': 'Enter your current password' });
  await b.type('New phone number', '+91 98765-43210');
  await b.type('Current password', 'x');
  await b.type('6-digit code', '123456');
  await b.press('Send the codes');
  await b.sends('POST', '/profile/contact/start', { value: '+919876543210', currentPassword: 'x', method: 'app', code: '123456', kind: 'phone' });
  await b.wrong({ 'New phone number': 'This number is taken', 'Current password': 'This is not your password' });
  await b.press('Send the codes');
  await b.page.findByText('Enter both codes');
  await b.press('Confirm');
  await b.wrong({ 'Code sent to a•@acme.com': 'Enter the 6 digits', 'Code sent to +91•': 'Enter the 6 digits' });
  await b.type('Code sent to a•@acme.com', '123 456');
  await b.type('Code sent to +91•', '654321');
  await b.press('Confirm');
  await b.sends('POST', '/profile/contact/confirm', { kind: 'phone', challenge: 'c2', oldCode: '123456', newCode: '654321' });
  await b.page.findByText('Your number is now +919876543210.');
});

test('changes that ask for the password: resetting the second step of someone, and deleting the account', async () => {
  let done: unknown;
  await b.show('/src/components/account/ResetTwoFactorDialog.tsx', 'ResetTwoFactorDialog', { email: 'ravi@acme.com', path: '/reset', onClose: noop, onDone: (result: unknown) => { done = result; } }, {
    answers: { 'GET /profile/two-factor': VIEW, 'POST /reset': { ok: 1 } },
  });
  await b.page.findByLabelText('Reason');
  await b.press('Reset');
  await b.wrong({ Reason: 'Say why, in at least 3 characters', 'Current password': 'Enter your current password' });
  await b.type('Reason', ' Lost the phone ');
  await b.type('Current password', 'x');
  await b.press('Reset');
  await b.sends('POST', '/reset', { reason: 'Lost the phone', currentPassword: 'x', email: 'ravi@acme.com' });
  await b.waitFor(() => assert.deepEqual(done, { ok: 1 }));

  const privacy = { asked: { minAge: 0, termsUrl: '', privacyUrl: '', termsVersion: '' }, consents: [], deletion: { allowed: true, days: 30, blocked: null, request: null } };
  await b.show('/src/components/profile/PrivacyTab.tsx', 'PrivacyTab', { user: USER }, { answers: { 'GET /profile/privacy': privacy, 'GET /profile/two-factor': VIEW } });
  await b.press(/^Delete my account/);
  await b.page.findByLabelText('Type asha@acme.com');
  await b.type('Why are you leaving?', 'x'.repeat(501));
  await b.click(b.within(b.page.getByRole('dialog')).getAllByRole('button').at(-1)!);
  await b.wrong({ 'Why are you leaving?': 'Use 500 characters or fewer', 'Current password': 'Enter your current password' });
  assert.deepEqual(b.sent, []);
});

test('the second step: the app is turned on with a code', async () => {
  await b.show('/src/components/security/TwoFactorCard.tsx', 'TwoFactorCard', {}, { answers: {
    'GET /profile/two-factor': VIEW, 'POST /profile/two-factor/app': { secret: 'ABCD', uri: 'otpauth://totp/x?secret=ABCD' }, 'POST /profile/two-factor/app/confirm': refused('code: This code is not right'),
  } });
  await b.press('Set up');
  await b.page.findByLabelText('Current password');
  await b.type('Current password', 'x');
  await b.press('Continue');
  await b.page.findByLabelText('Code from the app');
  await b.click(b.page.getByLabelText('Code from the app').closest('form')!.querySelector('[type=submit]')!);
  await b.wrong({ 'Code from the app': 'Enter the 6 digits' });
  await b.type('Code from the app', '123 456');
  await b.click(b.page.getByLabelText('Code from the app').closest('form')!.querySelector('[type=submit]')!);
  await b.sends('POST', '/profile/two-factor/app/confirm', { code: '123456' });
  await b.wrong({ 'Code from the app': 'This code is not right' });
});

test('the rules of an organization and of every account', async () => {
  const security = { org: { slug: 'acme', name: 'Acme' }, log: [], twoFactor: 'off', minAge: 0, version: 2, updatedAt: null, updatedBy: null, people: [] };
  await b.show('/src/pages/OrgSecurity.tsx', 'OrgSecurityPage', { back: '/my-organizations' }, { answers: { 'GET /platform/orgs//security': security, 'PUT /platform/orgs//security': security } });
  const AGE = 'Minimum age to create an account';
  await b.page.findByLabelText(AGE);
  await b.type(AGE, '');
  await b.press('Save');
  await b.wrong({ [AGE]: 'Enter a number' });
  await b.type(AGE, '121');
  await b.wrong({ [AGE]: 'Use 120 or less' });
  await b.type(AGE, '18');
  await b.press('Save');
  await b.sends('PUT', '/platform/orgs//security', { twoFactor: 'off', minAge: 18, version: 2 });

  const policy = { minAge: 0, termsUrl: '', privacyUrl: '', termsVersion: '', deletionOn: true, deletionDays: 30, version: 1 };
  await b.show('/src/pages/AccountRules.tsx', 'AccountRulesPage', {}, { answers: { 'GET /platform/accounts/policy': policy, 'GET /platform/accounts/deletions': { requests: [], runs: [] }, 'PUT /platform/accounts/policy': policy } });
  await b.page.findByLabelText('Link to the terms');
  await b.type('Link to the terms', 'acme.com');
  await b.type('Waiting days', '0');
  await b.press('Save');
  await b.wrong({ 'Link to the terms': 'Use a link that starts with https://', Version: 'Enter the version people agree to, such as its date', 'Waiting days': 'Use at least 1 day' });
  await b.type('Link to the terms', 'https://acme.com/terms');
  await b.type('Version', '2026-12');
  // A wrong number that is hidden with its switch goes back to the saved one, so it cannot stop the form unseen.
  const on = b.page.getByLabelText('People can delete their own account');
  await b.click(on);
  assert.ok(!b.page.queryByLabelText('Waiting days'));
  await b.click(on);
  assert.equal((b.field('Waiting days') as HTMLInputElement).value, '30');
  await b.type('Waiting days', '45');
  await b.click(on);
  await b.press('Save');
  await b.sends('PUT', '/platform/accounts/policy', { ...policy, termsUrl: 'https://acme.com/terms', termsVersion: '2026-12', deletionOn: false, deletionDays: 45 });
});

test('the details of an organization, for its owner', async () => {
  const profile = { legalName: 'Acme Ltd', country: 'IN', currency: 'INR', language: 'en', timeZone: 'Asia/Kolkata', fiscalYearStart: 4, taxSystem: 'none', taxNumber: '', registrationNumber: '', addressLine1: '', addressLine2: '', city: 'Pune', region: '', postalCode: '', industry: '', size: '' };
  const view = { org: { slug: 'acme', name: 'Acme' }, profile, version: 3 };
  const path = '/platform/orgs//profile';
  await b.show('/src/pages/OrgProfile.tsx', 'OrgProfilePage', { back: '/my-organizations' }, { answers: { [`GET ${path}`]: view, [`PUT ${path}`]: [refused('legalName: Not this one'), { ...view, version: 4 }] } });
  const choose = async (label: string, value: string) => b.change(await b.page.findByLabelText(label, { selector: 'select' }), value);
  assert.equal((await b.page.findByLabelText<HTMLSelectElement>('Its year starts in')).value, '4');
  assert.ok(!b.page.queryByLabelText('GSTIN'), 'no number is asked without a tax system');
  await choose('Tax system', 'gst');
  await b.type('GSTIN', '27AAPFU0939F1ZW');
  await b.press('Save details');
  await b.wrong({ GSTIN: 'Enter the GSTIN: 15 characters that add up, like 27AAPFU0939F1ZV' });
  assert.deepEqual(b.sent, []);
  await b.type('GSTIN', '27 aapfu0939f1zv');
  await choose('Its year starts in', '1');
  await b.press('Save details');
  const sent = { ...profile, taxSystem: 'gst', taxNumber: '27AAPFU0939F1ZV', fiscalYearStart: 1, version: 3 };
  await b.sends('PUT', path, sent);
  await b.wrong({ 'Legal name': 'Not this one' });
  await b.press('Save details');
  await b.page.findByText('The details were saved.');
});

test('the history of an organization', async () => {
  const line = (i: number) => ({ at: 1_700_000_000_000 - i, by: 'root@dashapp.cloud', what: `Change ${i}` });
  await b.show('/src/components/platform/OrgHistoryCard.tsx', 'OrgHistoryCard', { slug: 'acme' }, { answers: { 'GET /platform/orgs/acme/history': [Array.from({ length: 10 }, (_, i) => line(i))] } });
  await b.page.findByText('Change 7');
  assert.ok(!b.page.queryByText('Change 8'));
  await b.press('Show all 10');
  assert.ok(b.page.getByText('Change 9'));
  await b.show('/src/components/platform/OrgHistoryCard.tsx', 'OrgHistoryCard', { slug: 'acme' }, { answers: { 'GET /platform/orgs/acme/history': [[]] } });
  await b.page.findByText('Nothing was changed since the history is kept.');
});

test('a plan: prices are added and checked, an empty number is no limit, and it is given to an organization', async () => {
  const catalog = { domain: 'x', superadmin: {}, groups: [{ id: 'g', name: 'Work', summary: '' }], apps: [{ id: 'admin', name: 'Admin', group: 'g' }, { id: 'crm', name: 'CRM', group: 'g' }] };
  const plan = { id: 'a'.repeat(24), name: 'Start', description: '', interval: 'month', prices: [{ currency: 'USD', amount: 4900 }], trialDays: 14, seats: 3, portals: ['admin', 'crm'], aiMonthlyUsd: 5, offered: true, version: 1, organizations: 1 };
  await b.show('/src/pages/Plans.tsx', 'PlansPage', {}, { answers: { 'GET /platform/plans': [[plan]], 'GET /platform/catalog': catalog, 'POST /platform/plans': [refused('name: This name is used'), plan] } });
  await b.page.findByText('$49.00 a month');
  await b.page.findByText('Admin, CRM');
  await b.press('New plan');
  await b.press('Add a price');
  await b.press('Save plan');
  await b.wrong({ Name: 'Enter a name', 'Price 1': 'Enter an amount such as 49.00' });
  await b.type('Name', 'Pro');
  await b.type('Price 1', '99');
  await b.type('People', '25');
  await b.press('Save plan');
  await b.sends('POST', '/platform/plans', { name: 'Pro', description: '', interval: 'month', prices: [{ currency: 'USD', amount: '99' }], trialDays: 14, seats: 25, portals: null, aiMonthlyUsd: null, offered: true, version: 0 });
  await b.wrong({ Name: 'This name is used' });

  const view = { org: { slug: 'acme', name: 'Acme' }, version: 4, subscription: null, people: 2, plans: [plan], services: [], payments: [] };
  const given = { ...view, version: 5, subscription: { plan: plan.id, name: 'Start', status: 'active', endsAt: null, startedAt: 0, seats: 3, portals: ['admin', 'crm'], aiMonthlyUsd: 5, online: null } };
  await b.show('/src/pages/OrgPlan.tsx', 'OrgPlanPage', { back: '/organizations' }, { answers: { 'GET /auth/me': { user: USER, admin: true, db: null }, 'GET /platform/orgs//plan': view, 'GET /platform/plans': [[plan]], 'GET /platform/catalog': catalog, 'PUT /platform/orgs//plan': given } });
  await b.page.findByText(/Acme has no plan, so it has no limits/);
  await b.change(await b.page.findByLabelText('Plan'), plan.id);
  await b.page.findByLabelText('Last day');
  await b.press('Save');
  await b.sends('PUT', '/platform/orgs//plan', { plan: plan.id, trial: false, lastDay: '', version: 4 });
  await b.page.findByText('2 of 3');
});

test('paying online: choose a plan and a service, what is paid now, and cancelling', async () => {
  const plan = { id: 'a'.repeat(24), name: 'Start', description: '', interval: 'month', prices: [{ currency: 'USD', amount: 4900 }, { currency: 'INR', amount: 399900 }], trialDays: 14, seats: 3, portals: null, aiMonthlyUsd: null, offered: true, version: 1 };
  const view = { org: { slug: 'acme', name: 'Acme' }, version: 1, subscription: null, people: 2, plans: [plan], services: [{ id: 'stripe', name: 'Stripe' }, { id: 'razorpay', name: 'Razorpay' }], payments: [] };
  const answers = { 'GET /platform/catalog': { apps: [] } };
  await b.show('/src/pages/OrgPlan.tsx', 'OrgPlanPage', { back: '/my-organizations' }, { answers: { ...answers, 'GET /platform/orgs//plan': view, 'POST /platform/orgs//plan/checkout': refused('provider: Stripe did not answer. Try again.') } });
  await b.page.findByText('Choose a plan');
  assert.equal((b.page.getByRole('button', { name: 'Pay with Stripe' }) as HTMLButtonElement).disabled, true, 'choose a plan first');
  assert.equal(b.page.queryByText('Give it a plan'), null, 'only super-admins give plans');
  b.page.getByLabelText('Start').click();
  await b.page.findByLabelText('Currency');
  await b.change(b.page.getByLabelText('Currency'), 'INR');
  await b.press('Pay with Razorpay');
  await b.sends('POST', '/platform/orgs//plan/checkout', { plan: plan.id, currency: 'INR', provider: 'razorpay' });
  await b.page.findByText('Stripe did not answer. Try again.');

  const online = { provider: 'stripe', currency: 'USD', amount: 4900, interval: 'month', cancelling: false };
  const paying = { ...view, services: view.services, payments: [{ id: 'stripe:1', at: Date.now(), amount: 4900, currency: 'USD', paid: false, url: null }], subscription: { plan: plan.id, name: 'Start', status: 'pastDue', endsAt: Date.now() + 86_400_000, startedAt: 0, seats: 3, portals: null, aiMonthlyUsd: null, online } };
  const cancelled = { ...paying, subscription: { ...paying.subscription, status: 'cancelled', online: { ...online, cancelling: true } } };
  await b.show('/src/pages/OrgPlan.tsx', 'OrgPlanPage', { back: '/my-organizations' }, { answers: { ...answers, 'GET /platform/orgs//plan': paying, 'POST /platform/orgs//plan/cancel': cancelled } });
  await b.page.findByText(/The last payment did not go through/);
  await b.page.findByText('Failed');
  assert.equal(b.page.queryByText('Change the plan'), null, 'the plan that is paid is not offered again');
  await b.press('Cancel the plan');
  await b.page.findByText(/Nothing is deleted/);
  await b.press('Cancel the plan');
  await b.sends('POST', '/platform/orgs//plan/cancel', undefined);
  await b.page.findByText(/It was cancelled and is not paid again/);
});

test('dates and times: a person chooses how they read them, and the page follows', async () => {
  const chosen = { timeZone: 'Pacific/Kiritimati', dateFormat: 'yyyy-MM-dd', timeFormat: 'HH:mm' };
  await b.show('/src/components/profile/FormatsForm.tsx', 'FormatsForm', { user: USER, onSaved: noop }, { answers: { 'PUT /profile/formats': { ...USER, formats: chosen } } });
  await b.change(b.page.getByLabelText('Time zone'), chosen.timeZone);
  await b.change(b.page.getByLabelText('Date format'), chosen.dateFormat);
  await b.change(b.page.getByLabelText('Time format'), chosen.timeFormat);
  b.page.getByText('2026-12-31');
  await b.press('Save formats');
  await b.sends('PUT', '/profile/formats', chosen);
  await b.page.findByText(/Your formats were saved/);
});

test('a moment is shown in the time zone and format of the person', async () => {
  const user = { ...USER, photoVersion: null, createdAt: Date.UTC(2026, 0, 1, 23, 30), formats: { timeZone: 'Asia/Kolkata', dateFormat: 'dd/MM/yyyy', timeFormat: 'HH:mm' } };
  const answers = { 'GET /auth/me': { user, admin: false, db: null }, 'GET /profile': { user, loginHistory: [], activeSessions: 1, codesByEmail: false } };
  await b.show('/src/pages/Profile.tsx', 'ProfilePage', {}, { answers });
  await b.page.findByText(/Member since 02\/01\/2026/);
});

test('growth: every number can be read without the bars', async () => {
  const months = Array.from({ length: 12 }, (_, i) => ({ month: `2026-${String(i + 1).padStart(2, '0')}`, count: i === 4 ? 7 : 1 }));
  await b.show('/src/pages/Growth.tsx', 'GrowthPage', {}, { answers: { 'GET /platform/growth': {
    organizations: 1234, fresh: 3, people: 56, accounts: 78, states: { open: 1200, trial: 30, pastDue: 0, ended: 3, suspended: 1 },
    countries: [{ country: 'IN', count: 5 }, { country: '', count: 4 }], months, largest: [{ slug: 'oven', name: 'Oven', people: 12 }],
  } } });
  await b.page.findByText('1,234');
  b.page.getByLabelText('May 2026: 7');
  for (const text of ['India', 'Not said', 'Payment late']) b.page.getByText(text);
  assert.equal(b.page.getByRole('link', { name: 'Oven' }).getAttribute('href'), '/organizations/oven');
});

test('a company sets itself up: the form, the plan it tries and the code; or a closed door', async () => {
  await b.show('/src/pages/CompanySignUp.tsx', 'CompanySignUpPage', {}, { answers: { 'GET /auth/company': { open: false, plans: [] } } });
  await b.page.findByText(/New companies cannot sign up here at the moment/);

  const plan = { id: 'a'.repeat(24), name: 'Start', description: 'For small teams', interval: 'month', prices: [{ currency: 'USD', amount: 4900 }], trialDays: 14, seats: 3, portals: null, aiMonthlyUsd: null, offered: true, version: 1 };
  await b.show('/src/pages/CompanySignUp.tsx', 'CompanySignUpPage', {}, { answers: {
    'GET /auth/company': { open: true, plans: [plan] }, 'GET /auth/signup-rules': { minAge: 0, termsUrl: '', privacyUrl: '' },
    'POST /auth/company': { verify: { challenge: 'c1', sentTo: 'm••••@oven.com' } }, 'POST /auth/company/confirm': { id: '1', name: 'Mira', email: 'mira@oven.com' },
  } });
  await b.page.findByText('14 days free, then $49.00 a month. Up to 3 people');
  await b.press('Go on');
  await b.wrong({ 'Company name': 'Use at least 2 characters', 'Your full name': 'Enter your name', 'Work email': 'Enter a valid email address' });
  await b.page.findByText('Choose a plan');
  await b.type('Company name', 'Oven');
  await b.type('Your full name', 'Mira');
  await b.type('Work email', 'mira@oven.com');
  await b.type('Password', 'long enough');
  await b.click(b.page.getByRole('radio', { name: 'Start' }));
  await b.press('Go on');
  await b.sends('POST', '/auth/company', { company: 'Oven', name: 'Mira', email: 'mira@oven.com', password: 'long enough', dob: '', plan: plan.id });
  await b.page.findByText('We sent a code to m••••@oven.com.');
  await b.type('Code from the email', '123456');
  await b.press('Set up my company');
  await b.sends('POST', '/auth/company/confirm', { challenge: 'c1', code: '123456' });
});

test('continue with Google: the way there, coming back, its second step, and what went wrong', async () => {
  const ways = { google: true, company: false };
  await b.show('/src/pages/SignIn.tsx', 'SignInPage', { base: '/login/acme' }, { url: '/login/acme?next=%2Fprofile', answers: { 'GET /auth/ways': ways } });
  const link = await b.page.findByRole('link', { name: 'Continue with Google' });
  assert.equal(link.getAttribute('href'), '/api/auth/google?next=%2Fprofile&page=acme');

  await b.show('/src/pages/SignIn.tsx', 'SignInPage', {}, { url: '/signin?google=done', answers: { 'GET /auth/ways': ways, 'POST /auth/google/finish': { twoFactor: { challenge: 'c1', methods: ['app'], channel: null } } } });
  await b.page.findByLabelText('Code from your authenticator app');
  assert.deepEqual(b.sent.map((call) => call.path), ['/auth/google/finish'], 'asked once');

  await b.show('/src/pages/SignIn.tsx', 'SignInPage', {}, { url: '/signin?google=unknown', answers: { 'GET /auth/ways': { google: false, company: true } } });
  await b.page.findByText(/^No account here has the email address/);
  await b.page.findByRole('link', { name: 'Set it up' });
  assert.equal(b.page.queryByRole('link', { name: 'Continue with Google' }), null);
});
