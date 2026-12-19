import { z } from 'zod';
import { normalizeValue, type InputValue } from './recordValue.ts';
import type { ModuleField } from './types.ts';

export { normalizeValue, type InputValue } from './recordValue.ts';

/** Zod schema for a record form. On create, a missing (null) value takes the field's default. */
export function buildRecordSchema(fields: readonly ModuleField[], mode: 'create' | 'update') {
  const shape: Record<string, z.ZodType<InputValue>> = {};
  for (const field of fields) {
    shape[field.key] = z.unknown().transform((raw, ctx) => {
      const useDefault = mode === 'create' && (raw === null || raw === undefined) && field.defaultValue !== undefined;
      const result = normalizeValue(field, useDefault ? field.defaultValue : raw, mode);
      if ('error' in result) {
        ctx.issues.push({ code: 'custom', message: result.error, input: raw });
        return z.NEVER;
      }
      return result.value;
    });
  }
  return z.object(shape);
}

/** The fields a request should validate: all of them on create, only the ones sent on update (partial updates). */
export function prepareRecordInput(fields: readonly ModuleField[], mode: 'create' | 'update', body: unknown): { fields: ModuleField[]; input: Record<string, unknown> } {
  const raw = typeof body === 'object' && body !== null && !Array.isArray(body) ? (body as Record<string, unknown>) : {};
  const active = mode === 'create' ? [...fields] : fields.filter((field) => Object.hasOwn(raw, field.key));
  return { fields: active, input: Object.fromEntries(active.map((field) => [field.key, raw[field.key] ?? null])) };
}
