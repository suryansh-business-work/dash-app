/** The rules of the waitlist's forms: the limits and messages the server checks. */
import { rules, y } from '@dashapp/platform-ui';

/** The choice for somebody whose city is not on the list. */
export const ELSEWHERE = 'elsewhere';

export const joinSchema = y.object({
  place: y.string().required('Choose where.'),
  city: y.string().trim().default('').when('place', ([place], schema) => (place === ELSEWHERE ? schema.min(2, 'Enter your city.').max(80, 'Enter your city.').required('Enter your city.') : schema)),
  email: rules.email().required('Enter an email address like name@example.com.'),
  name: rules.text(120),
  website: y.string().default(''),
});

const needed = (max: number) => y.string().trim().default('').required(`Use from 1 to ${max} characters.`).max(max, `Use from 1 to ${max} characters.`);
export const launchSchema = y.object({ subject: needed(150), text: needed(4000) });
