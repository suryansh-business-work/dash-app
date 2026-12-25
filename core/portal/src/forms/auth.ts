/** Yup checks of the sign-in, sign-up and profile forms: the same rules and words as server/authSchemas.ts. */
import { object, string } from 'yup';
import { EMAIL } from '../../server/email.ts';
import { text, tooLong } from './check.ts';

export const email = text(254).lowercase().matches(EMAIL, 'Enter a valid email address');
/** A password that is there already; only a new one has to be long enough. */
export const knownPassword = (message = 'Enter your current password') => string().defined().min(1, message).max(128, tooLong(128));
export const newPassword = string().defined().min(8, 'Use at least 8 characters').max(128, 'Use 128 characters or fewer');
export const name = text(80).min(1, 'Enter your name');

function isRealPastDay(value: string): boolean {
  const date = new Date(`${value}T00:00:00Z`);
  return !Number.isNaN(date.getTime()) && date.toISOString().startsWith(value) && value >= '1900-01-01' && date.getTime() <= Date.now();
}

/** Optional date of birth as YYYY-MM-DD; '' clears it. */
export const dob = string().defined().trim()
  .matches(/^\d{4}-\d{2}-\d{2}$/, { message: 'Use the format YYYY-MM-DD', excludeEmptyString: true })
  .test('day', 'Enter a real date between 1900 and today', (value) => value === '' || isRealPastDay(value));

export const signInForm = object({ email, password: knownPassword('Enter your password') });
export const signUpForm = object({ name, email, password: newPassword, dob });
export const resetRequestForm = object({ email });
export const passwordResetForm = object({ password: newPassword });
export const passwordChangeForm = object({ currentPassword: knownPassword(), newPassword });
export const profileForm = object({ name, dob });
export const emailChangeForm = object({ email, currentPassword: knownPassword() });
