/** The Yup check of an integration's settings, built from its catalog fields: the same rules and words as server/catalog/schema.ts. */
import { boolean, mixed, number, object, string, type AnySchema } from 'yup';
import { fieldsFor, isSecret, type FieldSpec, type IntegrationDef, type Scope } from '../../server/catalog/index.ts';
import { isEmail } from '../../server/email.ts';
import { check, text, tooLong } from './check.ts';

const IPV4 = /^(25[0-5]|2[0-4]\d|1?\d?\d)(\.(25[0-5]|2[0-4]\d|1?\d?\d)){3}$/;
const HOST = /^(\*\.)?([a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9])?\.)*[a-z0-9-]{1,63}$/;

const dnsRecord = object({
  type: mixed().oneOf(['A', 'AAAA', 'CNAME', 'TXT', 'MX']).defined(),
  name: text(253, tooLong(253)).lowercase().min(1, 'Enter a name').matches(HOST, 'Enter a host name such as api.example.com'),
  content: text(2048, tooLong(2048)).min(1, 'Enter a value')
    .test('ipv4', 'Enter an IPv4 address', (value, { parent }) => parent.type !== 'A' || IPV4.test(value))
    .test('ipv6', 'Enter an IPv6 address', (value, { parent }) => parent.type !== 'AAAA' || value.includes(':')),
  proxied: boolean().defined().test('proxied', 'TXT and MX records cannot be proxied', (on, { parent }) => !on || (parent.type !== 'TXT' && parent.type !== 'MX')),
  priority: number().nonNullable('Invalid input: expected number, received null').integer('Invalid input: expected int, received number')
    .min(0, 'Too small: expected number to be >=0').max(65535, 'Too big: expected number to be <=65535'),
});

/** What is wrong with the records, all of it in one line because they share one message. */
function recordsProblem(json: string): string | null {
  let records: unknown;
  try {
    records = JSON.parse(json);
  } catch {
    return 'Records are not valid JSON';
  }
  if (!Array.isArray(records)) return 'Records are not valid JSON';
  const problems = records.flatMap((record, i) => {
    const result = check(dnsRecord, record);
    return 'errors' in result ? result.errors.map((message) => `Record ${i + 1}: ${message}`) : [];
  });
  return problems.join('; ') || null;
}

/** What is wrong with a value that is there; booleans are "true" or "false" and records a JSON string. */
function problemOf(field: FieldSpec, value: string): string | null {
  if (field.pattern && !new RegExp(field.pattern).test(value)) return field.patternMessage ?? `Check the format of ${field.label.toLowerCase()}`;
  if (field.type === 'url' && !URL.canParse(value)) return 'Enter a full URL starting with https://';
  if (field.type === 'email' && !isEmail(value)) return 'Enter a valid email address';
  if (field.type === 'number' && !/^\d+$/.test(value)) return 'Enter a whole number';
  if (field.type === 'select' && !field.options?.some((option) => option.value === value)) return 'Choose one of the options';
  return field.type === 'records' ? recordsProblem(value) : null;
}

function setting(field: FieldSpec, blankAllowed: boolean) {
  const max = field.type === 'multiline-secret' ? 20_000 : 2000;
  return string().trim().default('').max(max, tooLong(max)).test('setting', (value, { createError }) => {
    const message = value ? problemOf(field, value) : field.required && !blankAllowed ? `Enter ${field.label.toLowerCase()}` : null;
    return message ? createError({ message }) : true;
  });
}

/** Blank secrets keep the saved value; with `override` (an app's own settings) any blank field uses the global one. */
export function integrationForm(def: IntegrationDef, scope: Scope, override: boolean) {
  return object(Object.fromEntries(fieldsFor(def, scope).map((field): [string, AnySchema] => [field.key, setting(field, override || isSecret(field))])));
}
