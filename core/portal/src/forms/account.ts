/** Yup checks of the account forms: the same rules and words as server/account/schemas.ts. */
import { boolean, mixed, number, object, string, type AnyObjectSchema } from 'yup';
import { MAX_DELETION_DAYS, METHODS, RULES, type Method, type Rule } from '../../server/account/constants.ts';
import { email, knownPassword } from './auth.ts';
import { text, tooLong } from './check.ts';

/** Six digits, also when they are typed or pasted in two groups. */
const sixDigits = string().defined().transform((code: string) => code.replaceAll(/[\s-]/g, '')).matches(/^\d{6}$/, 'Enter the 6 digits');
/** Made by the server and carried along, not typed. */
const challenge = string().defined().min(1, 'Start again').max(100, tooLong(100));

/** The password, and the second step when it is on: what `ConfirmDialog` asks before something important changes. */
export const proofForm: AnyObjectSchema = object({
  currentPassword: knownPassword(),
  method: mixed<Method>().oneOf(METHODS),
  code: string().trim().max(40, tooLong(40)),
});
export const secondStepForm = object({ challenge, method: mixed<Method>().oneOf(METHODS).defined(), code: text(40, tooLong(40)).min(1, 'Enter the code') });
export const confirmAppForm = object({ code: sixDigits });
export const confirmMessageForm = object({ challenge, code: sixDigits });
export const confirmContactForm = object({ kind: mixed<'email' | 'phone'>().oneOf(['email', 'phone']).defined(), challenge, oldCode: sixDigits, newCode: sixDigits });

const phone = string().defined().transform((value: string) => value.replaceAll(/[\s().-]/g, ''))
  .matches(/^\+[1-9]\d{7,14}$/, 'Use the international format, such as +919876543210');
/** The new place, by what is changed. */
export const contactForms: Record<'email' | 'phone', AnyObjectSchema> = { email: object({ value: email }), phone: object({ value: phone }) };

export const deletionForm = object({ confirmEmail: text(254, tooLong(254)).lowercase(), reason: text(500) });
export const reasonForm = object({ reason: text(500).min(3, 'Say why, in at least 3 characters') });

const age = number().typeError('Enter a number').defined().integer('Use whole years').min(0, 'Enter a number').max(120, 'Use 120 or less');
const version = number().defined();
const link = text(300).test('https', 'Use a link that starts with https://', (value) => value === '' || (URL.canParse(value) && new URL(value).protocol === 'https:'));

export const orgSecurityForm = object({ twoFactor: mixed<Rule>().oneOf(RULES).defined(), minAge: age, version });
export const policyForm = object({
  minAge: age, termsUrl: link, privacyUrl: link,
  termsVersion: text(40).test('asked', 'Enter the version people agree to, such as its date', (value, { parent }) => value !== '' || (parent.termsUrl === '' && parent.privacyUrl === '')),
  deletionOn: boolean().defined(),
  deletionDays: number().typeError('Enter a number').defined().integer('Use whole days').min(1, 'Use at least 1 day').max(MAX_DELETION_DAYS, `Use ${MAX_DELETION_DAYS} days or fewer`),
  version,
});
