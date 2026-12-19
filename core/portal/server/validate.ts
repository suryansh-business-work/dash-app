import { z } from 'zod';

export class HttpError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

const RESERVED_SLUGS = new Set([
  'con', 'prn', 'aux', 'nul', 'node_modules', 'standards', 'skills', 'core', 'tools',
  ...Array.from({ length: 9 }, (_, i) => `com${i + 1}`),
  ...Array.from({ length: 9 }, (_, i) => `lpt${i + 1}`),
]);

export const displayNameSchema = z
  .string()
  .trim()
  .min(1, 'Enter a project name')
  .max(60, 'Use 60 characters or fewer')
  .regex(/^[\p{L}\p{N}][\p{L}\p{N} ._-]*$/u, 'Use letters, numbers, spaces, dots, hyphens or underscores');

export const standardTitleSchema = z
  .string()
  .trim()
  .min(2, 'Enter a title')
  .max(60, 'Use 60 characters or fewer')
  .regex(/^\p{L}[\p{L}\p{N} /&-]*$/u, 'Use letters, numbers, spaces, slashes, ampersands or hyphens');

export { toSlug } from './slug.ts';

export function assertUsableSlug(slug: string): string {
  if (!slug) throw new HttpError(400, 'The name must contain at least one letter or number');
  if (RESERVED_SLUGS.has(slug)) throw new HttpError(400, `"${slug}" is a reserved folder name`);
  return slug;
}

/** Converts a standard title to its file name, for example "Feature Flags" → "FEATURE_FLAGS". */
export function toStandardFileName(title: string): string {
  return title.toUpperCase().split(/[^A-Z0-9]/).filter(Boolean).join('_');
}

export function parseInput<T>(schema: z.ZodType<T>, value: unknown): T {
  const result = schema.safeParse(value);
  if (result.success) return result.data;
  const message = result.error.issues
    .map((issue) => `${issue.path.join('.') || 'input'}: ${issue.message}`)
    .join('; ');
  throw new HttpError(400, message);
}
