/** The server's checks of an organization's details. The web form checks the same with Yup (src/forms/orgProfile.ts; parity.test.ts there compares). */
import { z } from 'zod';
import { COUNTRIES, CURRENCIES, isTimeZone, LANGUAGES, plainNumber, SIZES, TAX_SYSTEMS, taxNumberProblem } from './orgProfileRules.ts';

const text = (max: number) => z.string().trim().max(max, `Use ${max} characters or fewer`);
const oneOf = (list: readonly string[], message: string) => z.string().refine((value) => value === '' || list.includes(value), message);

export const orgProfileSchema = z.object({
  legalName: text(200),
  country: oneOf(COUNTRIES, 'Choose a country'),
  currency: oneOf(CURRENCIES, 'Choose a currency'),
  language: oneOf(LANGUAGES, 'Choose a language'),
  timeZone: z.string().refine((value) => value === '' || isTimeZone(value), 'Choose a time zone'),
  fiscalYearStart: z.number('Choose a month').int('Choose a month').min(1, 'Choose a month').max(12, 'Choose a month'),
  taxSystem: z.enum(TAX_SYSTEMS, 'Choose a tax system'),
  taxNumber: text(40).transform(plainNumber),
  registrationNumber: text(60),
  addressLine1: text(200), addressLine2: text(200), city: text(100), region: text(100), postalCode: text(20),
  industry: text(80),
  size: z.enum(SIZES, 'Choose a size'),
  version: z.number().int().min(1),
}).superRefine((value, context) => {
  const problem = taxNumberProblem(value.taxSystem, value.taxNumber);
  if (problem) context.addIssue({ code: 'custom', path: ['taxNumber'], message: problem });
}).transform((value) => (value.taxSystem === 'none' ? { ...value, taxNumber: '' } : value));
