/** What the details of an organization can be, without Zod, so the form can use it too. */

export const TAX_SYSTEMS = ['none', 'vat', 'gst'] as const;
export type TaxSystem = (typeof TAX_SYSTEMS)[number];
export const SIZES = ['', '1-10', '11-50', '51-200', '201-1000', '1000+'] as const;

/** ISO 3166-1, as Intl.DisplayNames names them. */
export const COUNTRIES = (
  'AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ '
  + 'DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP '
  + 'KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM '
  + 'PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ '
  + 'UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS YE YT ZA ZM ZW'
).split(' ');
export const LANGUAGES = 'ar bn de en es fr gu hi id it ja kn ko ml mr nl or pa pl pt ru ta te th tr ur vi zh'.split(' ');
export const CURRENCIES: readonly string[] = Intl.supportedValuesOf('currency');

export function isTimeZone(value: string): boolean {
  if (!/^[A-Za-z0-9_+/-]{1,64}$/.test(value)) return false;
  try {
    new Intl.DateTimeFormat('en', { timeZone: value });
    return true;
  } catch {
    return false;
  }
}

export type OrgProfile = {
  legalName: string; country: string; currency: string; language: string; timeZone: string;
  /** The month its year starts in, 1 to 12. */
  fiscalYearStart: number;
  taxSystem: TaxSystem;
  /** Its VAT number or GSTIN. Empty with the tax system `none`. */
  taxNumber: string; registrationNumber: string;
  addressLine1: string; addressLine2: string; city: string; region: string; postalCode: string;
  industry: string; size: (typeof SIZES)[number];
};
export const EMPTY_PROFILE: OrgProfile = {
  legalName: '', country: '', currency: '', language: '', timeZone: '', fiscalYearStart: 1, taxSystem: 'none', taxNumber: '', registrationNumber: '',
  addressLine1: '', addressLine2: '', city: '', region: '', postalCode: '', industry: '', size: '',
};

/** Tax numbers are written with spaces, dots and dashes; the number is the same without them. */
export const plainNumber = (value: string): string => value.replaceAll(/[\s.-]/g, '').toUpperCase();

/**
 * A GSTIN: two digits for the state, the PAN, a number, Z and a check character. Each of the first 14 characters
 * (0 to 35) counts once or twice in turn; quotient and remainder by 36 are added. The same as Finance's tax.rs.
 */
export function isGstin(value: string): boolean {
  if (!/^\d{2}[A-Z]{5}\d{4}[A-Z][A-Z0-9]Z[A-Z0-9]$/.test(value)) return false;
  const digits = [...value].map((c) => Number.parseInt(c, 36));
  const sum = digits.slice(0, 14).reduce((all, digit, i) => {
    const part = digit * (i % 2 === 0 ? 1 : 2);
    return all + Math.floor(part / 36) + (part % 36);
  }, 0);
  return (36 - (sum % 36)) % 36 === digits[14];
}

/** What is wrong with the tax number for this tax system, or null. */
export function taxNumberProblem(system: string, number: string): string | null {
  if (system === 'gst') return isGstin(number) ? null : 'Enter the GSTIN: 15 characters that add up, like 27AAPFU0939F1ZV';
  if (system === 'vat') return /^[A-Z]{2}[A-Z0-9+*]{5,14}$/.test(number) ? null : 'Enter the VAT number with its country, like DE136695976';
  return null;
}
