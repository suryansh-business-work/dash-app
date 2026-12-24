/** The server's checks when a company signs itself up. The web form checks the same with Yup (src/forms/company.ts; parity.test.ts there compares). */
import { z } from 'zod';
import { signUpSchema } from '../authSchemas.ts';

export const companySchema = signUpSchema.extend({
  company: z.string().trim().min(2, 'Use at least 2 characters').max(80, 'Use at most 80 characters'),
  plan: z.string().regex(/^[0-9a-f]{24}$/, 'Choose a plan'),
});
export type CompanyInput = z.infer<typeof companySchema>;

export const companySettingsSchema = z.object({ open: z.boolean(), version: z.number().int().min(0) });
export type CompanySettings = z.infer<typeof companySettingsSchema>;
