/** Yup checks of an organization's details: the same rules and words as server/platform/orgProfileSchemas.ts. */
import { mixed, number, object, string } from 'yup';
import {
  COUNTRIES, CURRENCIES, isTimeZone, LANGUAGES, plainNumber, SIZES, TAX_SYSTEMS, taxNumberProblem, type OrgProfile, type TaxSystem,
} from '../../server/platform/orgProfileRules.ts';
import { text } from './check.ts';

const oneOf = (list: readonly string[], message: string) => string().defined().test('known', message, (value) => value === '' || list.includes(value));

export const orgProfileForm = object({
  legalName: text(200),
  country: oneOf(COUNTRIES, 'Choose a country'),
  currency: oneOf(CURRENCIES, 'Choose a currency'),
  language: oneOf(LANGUAGES, 'Choose a language'),
  timeZone: string().defined().test('zone', 'Choose a time zone', (value) => value === '' || isTimeZone(value)),
  fiscalYearStart: number().typeError('Choose a month').defined().integer('Choose a month').min(1, 'Choose a month').max(12, 'Choose a month'),
  taxSystem: mixed<TaxSystem>().oneOf(TAX_SYSTEMS, 'Choose a tax system').defined(),
  taxNumber: text(40).when('taxSystem', ([system], schema) => schema
    .transform((value: string) => plainNumber(value))
    .test('number', ({ value }: { value: string }) => taxNumberProblem(system as string, value) ?? '', (value) => taxNumberProblem(system as string, value ?? '') === null)),
  registrationNumber: text(60),
  addressLine1: text(200), addressLine2: text(200), city: text(100), region: text(100), postalCode: text(20),
  industry: text(80),
  size: mixed<OrgProfile['size']>().oneOf(SIZES, 'Choose a size').defined(),
  version: number().defined(),
}).transform((value: OrgProfile) => (value.taxSystem === 'none' ? { ...value, taxNumber: '' } : value));
