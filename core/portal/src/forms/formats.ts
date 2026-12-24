/** The Yup check of a person's time zone and formats: the same rules and words as server/account/formats.ts. */
import { object, string } from 'yup';
import { DATE_FORMATS, TIME_FORMATS } from '../../server/account/formatRules.ts';
import { isTimeZone } from '../../server/platform/orgProfileRules.ts';

const chosen = (values: readonly string[]) => string().defined().test('known', 'Choose a format from the list', (value) => values.includes(value));

export const formatsForm = object({
  timeZone: string().defined().test('zone', 'Choose a time zone from the list', (value) => value === '' || isTimeZone(value)),
  dateFormat: chosen(DATE_FORMATS),
  timeFormat: chosen(TIME_FORMATS),
});
