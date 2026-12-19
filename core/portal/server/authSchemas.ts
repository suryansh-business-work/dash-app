import { z } from 'zod';

/** The server's checks for signing in and up. The web forms check the same with Yup (src/forms/auth.ts; parity.test.ts there compares). */
export const emailSchema = z.string().trim().toLowerCase().max(254, 'Use 254 characters or fewer').pipe(z.email('Enter a valid email address'));

const ISO_DATE = /^\d{4}-\d{2}-\d{2}$/;

/** Optional date of birth as YYYY-MM-DD; an empty string clears it. */
export const dobSchema = z
  .string()
  .trim()
  .refine((value) => value === '' || ISO_DATE.test(value), 'Use the format YYYY-MM-DD')
  .refine((value) => {
    if (value === '') return true;
    const date = new Date(`${value}T00:00:00Z`);
    return !Number.isNaN(date.getTime()) && date.toISOString().startsWith(value) && value >= '1900-01-01' && date.getTime() <= Date.now();
  }, 'Enter a real date between 1900 and today');

export const signUpSchema = z.object({
  name: z.string().trim().min(1, 'Enter your name').max(80, 'Use 80 characters or fewer'),
  email: emailSchema,
  password: z.string().min(8, 'Use at least 8 characters').max(128, 'Use 128 characters or fewer'),
  /** Asked only where there is a minimum age; the server decides (account/policy.ts). */
  dob: dobSchema.optional(),
});

export const signInSchema = z.object({
  email: emailSchema,
  password: z.string().min(1, 'Enter your password').max(128),
});

export { RESET_MINUTES } from './account/constants.ts';

/** `page`: the organization's login link (/login/<page>) the person came through, so the email leads back to it. */
export const resetRequestSchema = z.object({ email: emailSchema, page: z.string().regex(/^[a-z0-9-]{3,40}$/).optional() });

export const passwordResetSchema = z.object({
  token: z.string().min(1, 'The link is not complete. Open it from the email again').max(100),
  password: z.string().min(8, 'Use at least 8 characters').max(128, 'Use 128 characters or fewer'),
});

export const passwordChangeSchema = z.object({
  currentPassword: z.string().min(1, 'Enter your current password').max(128),
  newPassword: z.string().min(8, 'Use at least 8 characters').max(128, 'Use 128 characters or fewer'),
});

export const profileSchema = z.object({
  name: z.string().trim().min(1, 'Enter your name').max(80, 'Use 80 characters or fewer'),
  dob: dobSchema,
});

export const emailChangeSchema = z.object({
  email: emailSchema,
  currentPassword: z.string().min(1, 'Enter your current password').max(128),
});

export type SignUpInput = z.infer<typeof signUpSchema>;
export type SignInInput = z.infer<typeof signInSchema>;
export type ResetRequestInput = z.infer<typeof resetRequestSchema>;
export type PasswordResetInput = z.infer<typeof passwordResetSchema>;
export type ProfileInput = z.infer<typeof profileSchema>;
export type EmailChangeInput = z.infer<typeof emailChangeSchema>;
export type PasswordChangeInput = z.infer<typeof passwordChangeSchema>;
