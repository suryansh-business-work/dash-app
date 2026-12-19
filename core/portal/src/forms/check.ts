/** What every form here shares: how Yup is run, the same in each, and the words Zod uses on the server for a plain limit. */
import { yupResolver } from '@hookform/resolvers/yup';
import type { FieldValues, Resolver } from 'react-hook-form';
import { mixed, string, ValidationError, type AnyObjectSchema, type AnySchema } from 'yup';

/** Checks a form with a Yup schema. The form gets what the schema made of the values: trimmed, and nothing it does not name. */
export function checkWith<T extends FieldValues>(schema: AnyObjectSchema): Resolver<T> {
  return yupResolver(schema, { stripUnknown: true }, { mode: 'sync' }) as unknown as Resolver<T>;
}

/** What a check made of a value, or what is wrong with it. */
export type Checked<T> = { value: T } | { errors: string[] };

/** One value on its own: what the schema made of it, or every message it got. */
export function check<T>(schema: AnySchema<T>, value: unknown): Checked<T> {
  try {
    return { value: schema.validateSync(value, { abortEarly: false }) as T };
  } catch (error) {
    if (error instanceof ValidationError) return { errors: error.errors };
    throw error;
  }
}

/** A field checked by a function, which gets what was typed and gives the value to send or says what is wrong. */
export function fieldOf<T extends object | string | number | boolean>(read: (typed: unknown) => Checked<T | null>) {
  return mixed<T>().nullable()
    .transform((_, typed: unknown) => {
      const result = read(typed);
      return 'value' in result ? result.value : typed;
    })
    .test('read', (_, context) => {
      const result = read((context as unknown as { originalValue: unknown }).originalValue);
      return 'value' in result || context.createError({ message: result.errors[0] });
    });
}

/** The server's words where a limit has none of its own. */
export const tooLong = (max: number): string => `Too big: expected string to have <=${max} characters`;
export const tooShort = (min: number): string => `Too small: expected string to have >=${min} characters`;

/** Trimmed text with a limit; '' is fine until `.min(1, …)` follows. */
export const text = (max: number, message = `Use ${max} characters or fewer`) => string().defined().trim().max(max, message);
