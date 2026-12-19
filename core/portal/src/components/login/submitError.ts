import type { FieldValues, Path, UseFormSetError } from 'react-hook-form';
import { ApiError } from '../../api.ts';

/**
 * Puts the server's messages on the fields of this form it named, and the focus in the first of them (`fields` is in
 * the order of the page). False when it named none: then its message belongs above or under the form.
 */
export function fieldErrors<T extends FieldValues>(error: unknown, fields: ReadonlyArray<Path<T>>, setError: UseFormSetError<T>): boolean {
  if (!(error instanceof ApiError)) return false;
  const named = fields.filter((field) => error.fields[field]);
  named.forEach((field, i) => setError(field, { message: error.fields[field] ?? '' }, { shouldFocus: i === 0 }));
  return named.length > 0;
}

/**
 * Puts a failed request where people see it: on its fields when the server named fields of this form, otherwise above
 * the form. A request that never reached the server says so.
 */
export function submitError<T extends FieldValues>(error: unknown, fields: ReadonlyArray<Path<T>>, setError: UseFormSetError<T>, setFormError: (message: string) => void): void {
  if (!(error instanceof ApiError)) setFormError('Could not reach the server. Check your connection and try again.');
  else if (!fieldErrors(error, fields, setError)) setFormError(error.message);
}
