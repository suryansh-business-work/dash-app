/** Yup checks when a company signs itself up: the same rules and words as server/platform/companySchemas.ts. */
import { object, string } from 'yup';
import { dob, email, name, newPassword } from './auth.ts';
import { text } from './check.ts';

export const companyForm = object({
  name, email, password: newPassword, dob,
  company: text(80, 'Use at most 80 characters').min(2, 'Use at least 2 characters'),
  plan: string().defined().matches(/^[0-9a-f]{24}$/, 'Choose a plan'),
});
