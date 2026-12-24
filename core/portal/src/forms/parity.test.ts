/** The web forms check with Yup, the server with Zod. Here both get the same values and must say and make the same. */
import assert from 'node:assert/strict';
import test from 'node:test';
import type { AnyObjectSchema } from 'yup';
import { z } from 'zod';
import {
  confirmAppSchema, confirmContactSchema, confirmMessageSchema, contactSchema, deletionSchema, orgSecuritySchema, policySchema, proofSchema, resetSchema, secondStepSchema,
} from '../../server/account/schemas.ts';
import { DATE_FORMATS, TIME_FORMATS } from '../../server/account/formatRules.ts';
import { formatsSchema } from '../../server/account/formats.ts';
import { emailChangeSchema, passwordChangeSchema, passwordResetSchema, profileSchema, resetRequestSchema, signInSchema, signUpSchema } from '../../server/authSchemas.ts';
import { CATALOG, fieldsFor, type IntegrationDef } from '../../server/catalog/index.ts';
import { buildSchema } from '../../server/catalog/schema.ts';
import { EMAIL } from '../../server/email.ts';
import { releaseConfigSchema } from '../../server/integrationSchemas.ts';
import { companySchema } from '../../server/platform/companySchemas.ts';
import { linkSlugSchema, loginPageSchema, portalLookSchema, standardPageSchema } from '../../server/platform/loginPageSchemas.ts';
import { orgProfileSchema } from '../../server/platform/orgProfileSchemas.ts';
import { EMPTY_PROFILE } from '../../server/platform/orgProfileRules.ts';
import { assignSchema, planSchema } from '../../server/platform/planSchemas.ts';
import { buildRecordSchema } from '../../server/portals/recordSchema.ts';
import type { ModuleField } from '../../server/portals/types.ts';
import { confirmAppForm, confirmContactForm, confirmMessageForm, contactForms, deletionForm, orgSecurityForm, policyForm, proofForm, reasonForm, secondStepForm } from './account.ts';
import { emailChangeForm, passwordChangeForm, passwordResetForm, profileForm, resetRequestForm, signInForm, signUpForm } from './auth.ts';
import { check, checkWith } from './check.ts';
import { companyForm } from './company.ts';
import { formatsForm } from './formats.ts';
import { integrationForm } from './integration.ts';
import { linkSlug, loginPageForm, portalLookForm, standardPageForm } from './loginPage.ts';
import { orgProfileForm } from './orgProfile.ts';
import { assignForm, planForm } from './plan.ts';
import { recordForm } from './record.ts';
import { releaseForm } from './release.ts';

type Values = Record<string, unknown>;
type Answer = { values: Values } | { errors: Record<string, string> };

function server(schema: z.ZodType, values: Values): Answer {
  const result = schema.safeParse(values);
  if (result.success) return { values: result.data as Values };
  const errors: Record<string, string> = {};
  for (const issue of result.error.issues) errors[issue.path.join('.')] ??= issue.message;
  return { errors };
}

/** Errors inside a list, such as `prices.0.amount`, by their whole name; `root` is the list itself. */
function flat(errors: object, before = ''): Array<[string, string]> {
  return Object.entries(errors).flatMap(([name, error]: [string, { message?: unknown }]) => {
    if (typeof error?.message === 'string') return [[name === 'root' ? before.slice(0, -1) : before + name, error.message] as [string, string]];
    return error && typeof error === 'object' && !('type' in error) ? flat(error, `${before}${name}.`) : [];
  });
}

async function web(schema: AnyObjectSchema, values: Values): Promise<Answer> {
  const { values: made, errors } = await checkWith<Values>(schema)(values, undefined, { fields: {}, shouldUseNativeValidation: false });
  const named = flat(errors);
  return named.length ? { errors: Object.fromEntries(named) } : { values: made };
}

/** Each field in turn gets its values, the others stay good. */
async function same(zod: z.ZodType, yup: AnyObjectSchema, good: Values, tries: Record<string, unknown[]>): Promise<void> {
  assert.ok('values' in server(zod, good), JSON.stringify(server(zod, good)));
  assert.deepEqual(await web(yup, good), server(zod, good));
  for (const [name, typed] of Object.entries(tries)) {
    for (const value of typed) {
      const values = { ...good, [name]: value };
      assert.deepEqual(await web(yup, values), server(zod, values), `${name}: ${JSON.stringify(value)?.slice(0, 80)}`);
    }
  }
}

const EMAILS = ['', '  ', 'a', 'a@b', 'a@b.co', ' Asha@Acme.COM ', 'a b@c.de', "o'n+x@a-b.co.uk", '.a@b.co', 'a..b@c.co', 'a@-b.co', 'a@b.c', 'ä@b.de', `${'a'.repeat(250)}@b.co`, 'a@b.co\n'];
const PASSWORDS = ['', ' ', '1234567', '12345678', 'x'.repeat(128), 'x'.repeat(129)];
const NAMES = ['', '   ', ' Asha ', 'x'.repeat(80), 'x'.repeat(81)];
const DAYS = ['', ' ', '1990-01-31', ' 1990-01-31 ', '1990-02-30', '1899-12-31', '1900-01-01', '2999-01-01', '31-01-1990', 'invalid'];
const CODES = ['', ' ', '123456', ' 123 456 ', '123-456', '12345', '1234567', 'abcdef'];

test('the address check is the one of z.email()', () => {
  assert.equal(EMAIL.source, z.regexes.email.source);
  assert.equal(EMAIL.flags, z.regexes.email.flags);
});

test('signing in and up, passwords and the profile', async () => {
  await same(signInSchema, signInForm, { email: 'a@b.co', password: 'secret' }, { email: EMAILS, password: PASSWORDS });
  await same(signUpSchema, signUpForm, { name: 'Asha', email: 'a@b.co', password: 'long enough', dob: '' }, { name: NAMES, email: EMAILS, password: PASSWORDS, dob: DAYS });
  await same(resetRequestSchema.omit({ page: true }), resetRequestForm, { email: 'a@b.co' }, { email: EMAILS });
  await same(passwordResetSchema.omit({ token: true }), passwordResetForm, { password: 'long enough' }, { password: PASSWORDS });
  await same(passwordChangeSchema, passwordChangeForm, { currentPassword: 'x', newPassword: 'long enough' }, { currentPassword: PASSWORDS, newPassword: PASSWORDS });
  await same(formatsSchema, formatsForm, { timeZone: '', dateFormat: '', timeFormat: '' }, { timeZone: ['UTC', 'Asia/Kolkata', 'Mars/Base', '<b>'], dateFormat: [...DATE_FORMATS, 'QQQ'], timeFormat: [...TIME_FORMATS, 'x'] });
  await same(profileSchema, profileForm, { name: 'Asha', dob: '' }, { name: NAMES, dob: DAYS });
  await same(emailChangeSchema, emailChangeForm, { email: 'a@b.co', currentPassword: 'x' }, { email: EMAILS, currentPassword: PASSWORDS });
});

test('the second step, contacts, deletion and the rules for accounts', async () => {
  const proof = { currentPassword: 'x' };
  await same(proofSchema, proofForm, proof, { currentPassword: PASSWORDS, method: ['app', 'message', 'recovery'], code: ['', ' 1 ', 'x'.repeat(41)] });
  await same(secondStepSchema, secondStepForm, { challenge: 'c', method: 'app', code: '123456' }, { challenge: ['', 'x'.repeat(101)], method: ['message'], code: ['', ' ', ' ab-cd ', 'x'.repeat(41)] });
  await same(confirmAppSchema, confirmAppForm, { code: '123456' }, { code: CODES });
  await same(confirmMessageSchema, confirmMessageForm, { challenge: 'c', code: '123456' }, { challenge: [''], code: CODES });
  await same(confirmContactSchema, confirmContactForm, { kind: 'email', challenge: 'c', oldCode: '123456', newCode: '654321' }, { kind: ['phone'], oldCode: CODES, newCode: CODES });
  const contact = (kind: 'email' | 'phone') => contactSchema.options.find((option) => option.shape.kind.value === kind)!.pick({ value: true });
  await same(contact('email'), contactForms.email, { value: 'a@b.co' }, { value: EMAILS });
  await same(contact('phone'), contactForms.phone, { value: '+919876543210' }, { value: ['', '+91 98765-43210', '(+1) 555.123.4567', '9876543210', '+0123456789', '+1234567', '+1234567890123456'] });
  await same(deletionSchema.pick({ confirmEmail: true, reason: true }), deletionForm, { confirmEmail: 'a@b.co', reason: '' }, { confirmEmail: ['', ' A@B.co ', 'x'.repeat(255)], reason: [' why ', 'x'.repeat(501)] });
  await same(resetSchema.pick({ reason: true }), reasonForm, { reason: 'Lost the phone' }, { reason: ['', ' ab ', ' abc ', 'x'.repeat(501)] });
  const AGES = [Number.NaN, 0, 18, 120, 121, -1, 1.5];
  await same(orgSecuritySchema, orgSecurityForm, { twoFactor: 'off', minAge: 0, version: 0 }, { twoFactor: ['any', 'app'], minAge: AGES });
  const policy = { minAge: 0, termsUrl: '', privacyUrl: '', termsVersion: '', deletionOn: false, deletionDays: 30, version: 3 };
  const LINKS = ['', ' ', 'https://a.co/terms', 'http://a.co', 'a.co', `https://a.co/${'x'.repeat(300)}`];
  await same(policySchema, policyForm, policy, { minAge: AGES.slice(1), deletionOn: [true], deletionDays: [1, 90, 91, 0, 2.5], termsVersion: ['1', 'x'.repeat(41)], termsUrl: LINKS, privacyUrl: LINKS });
  await same(policySchema, policyForm, { ...policy, termsVersion: '2026-01' }, { minAge: AGES, deletionDays: [Number.NaN], termsUrl: LINKS, privacyUrl: LINKS });
});

test('the login pages: link, words, colour and contact', async () => {
  const SLUGS = ['', ' ', 'ab', 'acme', ' Acme ', 'acme-', '-acme', 'a--b', 'a b c', 'admin', 'my-dashapp', 'x'.repeat(40), 'x'.repeat(41)];
  for (const slug of SLUGS) {
    const there = linkSlugSchema.safeParse(slug);
    assert.deepEqual(check(linkSlug, slug), there.success ? { value: there.data } : { errors: there.error.issues.map((issue) => issue.message) }, slug);
  }
  const COLORS = ['', ' ', '#4A1FB8', ' #4a1fb8 ', '#123', 'red'];
  const words = { heading: ['x'.repeat(80), ' Hi ', 'x'.repeat(81)], text: ['x'.repeat(301)], imageAlt: ['x'.repeat(161)], panelTitle: ['x'.repeat(61)], panelText: ['x'.repeat(141)] };
  const panel = { imageAlt: '', panelTitle: '', panelText: '' };
  const page = { enabled: false, slug: '', heading: '', text: '', ...panel, imageSide: 'left', brandColor: '#4a1fb8', support: '', showSignUp: true };
  const tries = {
    ...words, slug: SLUGS, imageSide: ['right', 'full'], brandColor: COLORS, showSignUp: [false],
    support: [' help@acme.com ', 'mailto:help@acme.com', 'mailto:help@acme.com?cc=x@y.z', 'help@', 'https://acme.com/help', 'http://acme.com', 'https://u:p@acme.com', 'https://localhost', 'x'.repeat(301)],
  };
  await same(loginPageSchema, loginPageForm, page, tries);
  await same(loginPageSchema, loginPageForm, { ...page, enabled: true, slug: 'acme' }, tries);
  await same(standardPageSchema, standardPageForm, { ...panel, imageSide: 'left' }, { ...words, heading: [], text: [], imageSide: ['full'] });
  await same(portalLookSchema, portalLookForm, { heading: '', text: '', ...panel, brandColor: '' }, { ...words, brandColor: COLORS });
});

test('a company that signs itself up', async () => {
  const good = { company: 'Acme', plan: 'a'.repeat(24), name: 'Asha', email: 'a@b.co', password: 'long enough', dob: '' };
  await same(companySchema, companyForm, good, { company: ['', ' a ', ' ab ', 'x'.repeat(81)], plan: ['', 'x'], name: NAMES, email: EMAILS, password: PASSWORDS, dob: DAYS });
});

test('plans, and giving one', async () => {
  const plan = { name: 'Start', description: '', interval: 'month', prices: [], trialDays: 14, seats: null, portals: null, aiMonthlyUsd: null, offered: true, version: 0 };
  const price = (currency: string, amount: string) => ({ currency, amount });
  await same(planSchema, planForm, plan, {
    name: NAMES, description: ['x'.repeat(301)], interval: ['year', 'week'], trialDays: [0, 365, 366, -1, 1.5, Number.NaN], seats: [1, 0, 1.5, 100_000, 100_001, Number.NaN], portals: [[], ['crm']],
    aiMonthlyUsd: [0, 0.5, -1, 1_000_001, Number.NaN], offered: [false],
    prices: [[price('USD', ' 49.00 ')], [price('USD', '')], [price('USD', '1'), price('INR', '1.005')], [price('JPY', '1.5')], [price('XXX', '1')], [price('USD', '1'), price('USD', '2')]],
  });
  await same(assignSchema, assignForm, { plan: '', trial: false, lastDay: '', version: 1 }, { plan: ['a'.repeat(24), 'x'], trial: [true], lastDay: ['2026-01-31', '2026-13-01', '31-01-2026', 'soon'] });
});

test('the release settings of an app', async () => {
  const IDS = ['', 'com.example.app', ' com.example.app ', 'app', 'com.my-app', 'com.example.', 'com.1a'];
  await same(releaseConfigSchema, releaseForm, { iosBundleId: 'com.a.b', androidPackage: 'com.a.b', githubRepo: 'a/b', branch: 'main', slackChannelId: '' }, {
    iosBundleId: IDS, androidPackage: IDS, githubRepo: ['', 'a', ' a/b.c ', 'a/b/c'], branch: ['', 'feat/x', 'a b', 'x'.repeat(101)], slackChannelId: ['C0123456789', ' G0123456789 ', 'c012', 'C1'],
  });
});

const NUMBERS = ['', ' ', '12', '1,200.506', '-5', 'abc', '1e13'];
const TYPED: Record<ModuleField['type'], unknown[]> = {
  text: ['', ' x ', 'x'.repeat(501)], longtext: ['x'.repeat(501), 'x'.repeat(10_001)], email: EMAILS, url: ['https://a.co', 'a.co'], phone: ['+91 98765 43210', '12'],
  date: [...DAYS], datetime: ['2026-01-31T10:00', 'invalid'], number: NUMBERS, currency: NUMBERS, boolean: [true, false],
  select: ['', 'new', 'old'], multiselect: [[], ['new', 'new'], ['old']], tags: [[], [' a ', 'a', ''], ['x'.repeat(41)], Array.from({ length: 31 }, (_, i) => `t${i}`)], secret: ['', 'x', 'x'.repeat(5001)],
};

test('records: every kind of field, when it is made and when it is changed', async () => {
  for (const type of Object.keys(TYPED) as Array<ModuleField['type']>) {
    for (const required of [true, false]) {
      const field: ModuleField = { key: 'it', label: 'Thing', type, required, options: [{ value: 'new', label: 'New' }], ...(type === 'text' ? { pattern: '^[^!]*$' } : {}) };
      for (const mode of ['create', 'update'] as const) {
        for (const value of [...TYPED[type], '!']) {
          const values = { it: value };
          assert.deepEqual(await web(recordForm([field], mode), values), server(buildRecordSchema([field], mode), values), `${mode} ${type} ${JSON.stringify(value).slice(0, 60)}`);
        }
      }
    }
  }
});

test('integrations: every field of the catalog', async () => {
  const SETTINGS = ['', ' ', 'x', ' 12 ', '1.5', 'true', 'https://a.co/b', 'http://', 'a@b.co', 'x'.repeat(2001), 'x'.repeat(20_001), '[]'];
  for (const def of CATALOG) {
    for (const scope of ['global', 'app'] as const) {
      const fields = fieldsFor(def, scope);
      const [zod, yup] = [buildSchema(def, scope, { blankSecretsAllowed: true, override: scope === 'app' }), integrationForm(def, scope, scope === 'app')];
      for (const typed of SETTINGS) {
        // A switch only gives true or false, and the records have an editor of their own (below).
        const values = Object.fromEntries(fields.map((f) => [f.key, f.type === 'boolean' ? 'true' : f.type === 'records' ? '[]' : typed]));
        assert.deepEqual(await web(yup, values), server(zod, values), `${def.id} ${scope} ${typed.slice(0, 30)}`);
      }
      for (const option of fields.flatMap((f) => (f.options ?? []).map((o) => [f.key, o.value]))) {
        assert.equal((await web(yup, Object.fromEntries([option])) as { errors?: Values }).errors?.[String(option[0])], undefined);
      }
    }
  }
});

test('DNS records say which one is wrong and how', async () => {
  const def = { id: 'x', fields: [{ key: 'records', label: 'Records', type: 'records', help: '' }] } as unknown as IntegrationDef;
  const [zod, yup] = [buildSchema(def, 'global', { blankSecretsAllowed: true, override: false }), integrationForm(def, 'global', false)];
  const good = { type: 'A', name: 'api.example.com', content: '10.0.0.1', proxied: true };
  const changes: Values[] = [
    {}, { name: '' }, { name: 'a b' }, { name: ' API.Example.com ' }, { name: '*.example.com' }, { name: `${'x'.repeat(260)}` }, { content: '' }, { content: 'x' }, { content: '300.1.1.1' },
    { type: 'AAAA' }, { type: 'AAAA', content: '::1' }, { type: 'CNAME', content: 'a.co' }, { type: 'TXT' }, { type: 'MX', proxied: false, priority: 10 }, { priority: -1 }, { priority: 1.5 }, { priority: 70_000 },
    { priority: null }, { name: '', content: '' }, { content: 'x'.repeat(2049), type: 'TXT', proxied: false },
  ];
  const lists = [[], ...changes.map((change) => [{ ...good, ...change }]), [good, { ...good, name: '' }, { ...good, type: 'MX', content: '' }]];
  for (const list of lists) {
    const values = { records: JSON.stringify(list) };
    assert.deepEqual(await web(yup, values), server(zod, values), values.records.slice(0, 120));
  }
  assert.deepEqual(await web(yup, { records: '{' }), server(zod, { records: '{' }));
  assert.deepEqual(await web(yup, { records: '{}' }), { errors: { records: 'Records are not valid JSON' } });
});

test('a fault in a check is not shown as a wrong value', () => {
  assert.throws(() => check(linkSlug.test('broken', 'x', () => { throw new TypeError('broken'); }), 'acme'), /broken/);
});

test('the details of an organization', async () => {
  const long = (max: number) => ['', ' Acme ', 'x'.repeat(max), 'x'.repeat(max + 1)];
  const good = { ...EMPTY_PROFILE, version: 1 };
  await same(orgProfileSchema, orgProfileForm, good, {
    legalName: long(200), registrationNumber: long(60), addressLine1: long(200), addressLine2: long(200), city: long(100), region: long(100), postalCode: long(20), industry: long(80),
    country: ['IN', 'in', 'XX'], currency: ['INR', 'inr', 'XYZ'], language: ['hi', 'xx'], timeZone: ['Asia/Kolkata', 'UTC', 'Mars/Base', 'a b'], fiscalYearStart: [4, 0, 13, 1.5, Number.NaN],
    taxSystem: ['none', 'sales'], taxNumber: ['27AAPFU0939F1ZV'], size: ['11-50', '7'],
  });
  await same(orgProfileSchema, orgProfileForm, { ...good, taxSystem: 'gst', taxNumber: ' 27 aapfu0939f-1zv ' }, { taxNumber: ['', '27AAPFU0939F1ZW', '27AAPFU0939F1Z', 'DE136695976'] });
  await same(orgProfileSchema, orgProfileForm, { ...good, taxSystem: 'vat', taxNumber: 'de 136.695.976' }, { taxNumber: ['', '136695976', 'DE1'] });
});
