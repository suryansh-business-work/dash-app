/** The server's checks of the account pages. The web forms check the same with Yup (src/forms/account.ts; parity.test.ts there compares). */
import { z } from 'zod';
import { dobSchema, emailSchema } from '../authSchemas.ts';
import { CHANNELS, MAX_DELETION_DAYS, METHODS, RULES } from './constants.ts';

export * from './constants.ts';

const token = z.string().min(1, 'Start again').max(100);
/** Six digits, also when they are typed or pasted in two groups. */
const sixDigits = z.string().trim().transform((code) => code.replaceAll(/[\s-]/g, '')).pipe(z.string().regex(/^\d{6}$/, 'Enter the 6 digits'));
const anyCode = z.string().trim().min(1, 'Enter the code').max(40);
const password = z.string().min(1, 'Enter your current password').max(128);
const reason = z.string().trim().min(3, 'Say why, in at least 3 characters').max(500, 'Use 500 characters or fewer');

export const secondStepSchema = z.object({ challenge: token, method: z.enum(METHODS), code: anyCode });
export const challengeSchema = z.object({ challenge: token });

/** Confirms that it is really them before something important changes: the password, and the second step when it is on. */
export const proofSchema = z.object({
  currentPassword: password, method: z.enum(METHODS).optional(), code: z.string().trim().max(40).optional(), challenge: z.string().max(100).optional(),
});
export const confirmAppSchema = z.object({ code: sixDigits });
export const startMessageSchema = proofSchema.extend({ channel: z.enum(CHANNELS) });
export const confirmMessageSchema = z.object({ challenge: token, code: sixDigits });

export const phoneSchema = z.string().trim().transform((value) => value.replaceAll(/[\s().-]/g, '')).pipe(z.string().regex(/^\+[1-9]\d{7,14}$/, 'Use the international format, such as +919876543210'));
export const contactSchema = z.discriminatedUnion('kind', [
  proofSchema.extend({ kind: z.literal('email'), value: emailSchema }),
  proofSchema.extend({ kind: z.literal('phone'), value: phoneSchema }),
]);
export const confirmContactSchema = z.object({ kind: z.enum(['email', 'phone']), challenge: token, oldCode: sixDigits, newCode: sixDigits });

export const deletionSchema = proofSchema.extend({ confirmEmail: z.string().trim().toLowerCase().max(254), reason: z.string().trim().max(500, 'Use 500 characters or fewer').default('') });
export const resetSchema = proofSchema.extend({ email: emailSchema, reason });

const age = z.number('Enter a number').int('Use whole years').min(0).max(120, 'Use 120 or less');
const link = z.string().trim().max(300, 'Use 300 characters or fewer').refine((value) => value === '' || (URL.canParse(value) && new URL(value).protocol === 'https:'), 'Use a link that starts with https://');

export const orgSecuritySchema = z.object({ twoFactor: z.enum(RULES), minAge: age, version: z.number().int().min(0) });
export type OrgSecurityInput = z.infer<typeof orgSecuritySchema>;

export const policySchema = z.object({
  /** People younger than this cannot create an account; 0 asks nobody. */
  minAge: age,
  termsUrl: link, privacyUrl: link,
  /** The date or number of the terms people agree to. Changing it asks everyone again. */
  termsVersion: z.string().trim().max(40, 'Use 40 characters or fewer'),
  /** May people delete their own account, and after how many days it happens. */
  deletionOn: z.boolean(),
  deletionDays: z.number('Enter a number').int('Use whole days').min(1, 'Use at least 1 day').max(MAX_DELETION_DAYS, `Use ${MAX_DELETION_DAYS} days or fewer`),
  version: z.number().int().min(0),
}).refine((value) => value.termsVersion !== '' || (value.termsUrl === '' && value.privacyUrl === ''), { path: ['termsVersion'], message: 'Enter the version people agree to, such as its date' });
export type PolicyInput = z.infer<typeof policySchema>;
export const DEFAULT_POLICY: PolicyInput = { minAge: 0, termsUrl: '', privacyUrl: '', termsVersion: '', deletionOn: false, deletionDays: 30, version: 0 };

/** Full years between a date of birth (YYYY-MM-DD) and a day. */
export function ageOn(dob: string, today = new Date()): number {
  const [year = 0, month = 0, day = 0] = dob.split('-').map(Number);
  const before = today.getUTCMonth() + 1 < month || (today.getUTCMonth() + 1 === month && today.getUTCDate() < day);
  return today.getUTCFullYear() - year - (before ? 1 : 0);
}

export { dobSchema };
export type Proof = z.infer<typeof proofSchema>;
