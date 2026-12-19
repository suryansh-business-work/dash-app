/** The Yup check of a record form, built from the module's fields. Each value runs through the server's own rules (recordValue.ts). */
import { object, type AnySchema } from 'yup';
import { normalizeValue, type InputValue } from '../../server/portals/recordValue.ts';
import type { ModuleField } from '../../server/portals/types.ts';
import { fieldOf } from './check.ts';

export function recordForm(fields: readonly ModuleField[], mode: 'create' | 'update') {
  return object(Object.fromEntries(fields.map((field): [string, AnySchema] => [field.key, fieldOf<NonNullable<InputValue>>((typed) => {
    const result = normalizeValue(field, typed, mode);
    return 'error' in result ? { errors: [result.error] } : result;
  })])));
}
