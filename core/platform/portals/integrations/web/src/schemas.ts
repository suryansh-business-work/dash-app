/** The Integrations forms' checks, in the server's words (store.rs, routes.rs), so a slip shows before anything is sent. */
import { rules, y } from '@dashapp/platform-ui';
import type { Provider, ProviderField } from './types.ts';

/** "mail.example.com": no scheme, path or space. */
const HOST = /^(?=.{1,253}$)([\p{L}\p{N}]([\p{L}\p{N}-]{0,61}[\p{L}\p{N}])?\.)+[\p{L}\p{N}]([\p{L}\p{N}-]{0,61}[\p{L}\p{N}])?$/u;

function isJsonObject(v: string): boolean {
  try {
    const data: unknown = JSON.parse(v);
    return typeof data === 'object' && data !== null && !Array.isArray(data);
  } catch {
    return false;
  }
}

/** What a kind of field takes. */
const KINDS: Record<string, { ok: (v: string) => boolean; say: string } | undefined> = {
  email: {
    // "Acme <hi@acme.com>" is fine too.
    ok: (v) => {
      const [user, host, more] = v.replace(/^.*<(.*)>$/, '$1').trim().split('@');
      return !!user && !/\s/.test(user) && more === undefined && HOST.test(host ?? '');
    },
    say: 'Enter an email address.',
  },
  phone: { ok: (v) => /^[\d+\-() ]+$/.test(v) && /^\d{7,15}$/.test(v.replace(/\D/g, '')), say: 'Enter a phone number with its country code.' },
  host: { ok: (v) => v === 'localhost' || HOST.test(v) || /^[\da-f:]*:[\da-f:.]*$/i.test(v), say: 'Enter a server name like mail.example.com, without https://.' },
  json: { ok: isJsonObject, say: 'Paste the whole JSON file.' },
  url: { ok: (v) => rules.url().isValidSync(v), say: 'Enter a full link starting with https://.' },
  number: { ok: (v) => Number.isFinite(Number(v)), say: 'Enter a number.' },
};

/**
 * The problem with a provider field's value, if any. A provider `pattern` (`^pk\.`) is a JavaScript RegExp tested
 * against the value, like the server does. Blank values pass: a blank secret keeps the saved one.
 */
export function fieldProblem(field: ProviderField, value: string): string | undefined {
  const v = value.trim();
  if (!v) return undefined;
  const shape = KINDS[field.type ?? ''];
  if (shape && !shape.ok(v)) return shape.say;
  if (!field.pattern) return undefined;
  let re: RegExp;
  try {
    re = new RegExp(field.pattern);
  } catch {
    return undefined; // The server checks it anyway.
  }
  return re.test(v) ? undefined : `${field.label} does not look right.`;
}

const providerField = (field: ProviderField, saved: boolean) => {
  const text = y.string().trim().default('').test('kind', (value, at) => {
    const problem = fieldProblem(field, value);
    return problem ? at.createError({ message: problem }) : true;
  });
  return field.required && !saved && field.default === undefined ? text.required(`${field.label} is required.`) : text;
};

/** A connection of this provider; `saved` are the secrets it has already, which may stay blank. */
export const connectionSchema = (provider: Provider, saved: readonly string[]) =>
  y.object({
    name: y.string().trim().required('Name the connection.'),
    values: y.object(Object.fromEntries(provider.fields.map((f) => [f.key, providerField(f, saved.includes(f.key))]))),
    isDefault: y.boolean().required(),
    portals: y.array(y.string().required()).required(),
    notes: rules.text(1000),
    code: rules.text(10),
  });

export const requestSchema = y.object({
  title: y.string().trim().required('Name the integration.').max(500),
  group: y.string().required(),
  website: rules.url(),
  details: rules.text(5000),
});

/** Providers that send one thing only: an OTP widget sends a sign-in code, never typed text. */
export const isCodeOnly = (provider: Provider) => provider.id === 'msg91-otp';

/** What a test through this provider cannot go without. */
export function needsOf(provider: Provider) {
  const { id, category } = provider;
  return {
    agent: category === 'voice',
    to: !['ai', 'social', 'chat'].includes(category) || id === 'slack',
    subject: category === 'email',
    title: id === 'youtube',
    body: !['youtube', 'web-push'].includes(id) && category !== 'voice' && !isCodeOnly(provider),
    mediaUrl: id === 'youtube' || id === 'instagram',
  };
}

export function sendSchema(provider: Provider) {
  const needs = needsOf(provider);
  return y.object({
    agent: needs.agent ? rules.text(40).required() : rules.text(40),
    // A browser's subscription and an app's token are long.
    to: provider.category === 'email' ? rules.email().required() : needs.to ? rules.text(5000).required() : rules.text(5000),
    subject: needs.subject ? rules.text().required() : rules.text(),
    title: needs.title ? rules.text().required() : rules.text(),
    template: rules.text(),
    language: rules.text(20),
    // A template needs no variables.
    body: rules.text(20_000).when('template', ([template], s) => (needs.body && !template ? s.required() : s)),
    mediaUrl: needs.mediaUrl ? rules.url().required() : rules.url(),
    link: rules.url(),
  });
}

export const codeSchema = y.object({ code: y.string().trim().required('Enter the code they received.').max(10), channel: rules.text(20) });

const amount = (say: string) => y.number().typeError(say).min(0, say);
/** What a parcel costs: the carriers' answer depends on where it goes, its weight and what is collected at the door. */
export const ratesSchema = y.object({
  toPostcode: y.string().trim().required('Enter the postcode it goes to.').max(20),
  weightKg: y.number().typeError('Enter a weight above 0.').required('Enter a weight above 0.').moreThan(0, 'Enter a weight above 0.'),
  cod: amount('Enter an amount of 0 or more.'),
});

/** Passphrases seal the secrets in the file; the server refuses shorter ones. */
const PASSPHRASE = 'Use at least 10 characters.';
export const exportSchema = y.object({
  withSecrets: y.boolean().required(),
  passphrase: y.string().default('').when('withSecrets', ([on], s) => (on ? s.required(PASSPHRASE).min(10, PASSPHRASE) : s)),
  code: rules.text(10),
  again: y.string().default('').when(['withSecrets', 'passphrase'], ([on, passphrase], s) => (on ? s.oneOf([passphrase], 'The two passphrases differ.') : s)),
});

export const importSchema = y.object({ file: y.mixed<{ name: string; data: unknown }>().required('Choose a file.'), passphrase: y.string().default(''), code: rules.text(10) });

/** A DNS record, in the server's words (dns.rs). */
export const dnsSchema = y.object({
  type: y.string().required('Choose the type.'),
  name: y.string().trim().required('Write the name: @ for the domain itself, or like www.').matches(/^[A-Za-z0-9_.*@-]+$/, 'Use letters, digits, - and _ only.').max(253),
  content: y.string().trim().required('Write what it points to or says.').max(2048),
  ttl: y.number().typeError('Use 1 for automatic, or 30 to 86400 seconds.').test('ttl', 'Use 1 for automatic, or 30 to 86400 seconds.', (v) => v === 1 || (Number(v) >= 30 && Number(v) <= 86_400)).required(),
  priority: y.string().default('').when('type', ([type], s) => (type === 'MX' ? s.trim().required('Write the priority of the mail server, like 10.').matches(/^\d{1,5}$/, 'Use a whole number.') : s)),
  proxied: y.boolean().required(),
});

/** A Vobiz application: only https addresses, never a key in them. */
const https = (label: string, needed: boolean) => {
  const s = rules.url().test('https', `The ${label} address has to start with https://.`, (v) => !v || v.startsWith('https://'));
  return needed ? s.required(`Write the ${label} address.`) : s;
};
export const appSchema = y.object({
  name: y.string().trim().required('Name the application.').matches(/^[A-Za-z0-9_-]+$/, 'The name may hold only letters, digits, - and _.').max(64),
  answerUrl: https('answer', true),
  hangupUrl: https('hangup', false),
  fallbackUrl: https('fallback', false),
});

export const agentSchema = y.object({ enabled: y.boolean().required(), callerId: y.string().trim().default('').test('number', 'Write the number with its country code, like +919876543210.', (v) => !v || /^\+?\d{8,15}$/.test(v)) });
export const codeOnlySchema = y.object({ code: y.string().trim().required('Enter the code from your email.').max(10) });
export const uploadSchema = y.object({ file: y.mixed<File>().required('Choose a file.'), folder: rules.text() });

const price = () => amount('A number, 0 or more.');
export const priceSchema = y.object({ input: price(), output: price(), ends: rules.day() });
export const limitsSchema = y.object({ dearInput: price(), dearOutput: price(), warnDays: rules.whole(1, 365, 'A whole number from 1 to 365.') });
export const taskSchema = y.object({ model: rules.text(), features: rules.text(5000) });
