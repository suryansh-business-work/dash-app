import { z } from 'zod';
import { CUSTOM_FIELD_TYPES, EMPTY_CUSTOMIZATION, isChoice, SYSTEM_KEYS, type ModuleCustomization, type ModuleDef, type ModuleField } from './types.ts';

export { EMPTY_CUSTOMIZATION, type ModuleCustomization } from './types.ts';

const optionSchema = z.object({
  value: z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,39}$/, 'Option values use lowercase letters, numbers and hyphens'),
  label: z.string().trim().min(1, 'Enter an option label').max(40, 'Use 40 characters or fewer'),
});

const optionListSchema = z.array(optionSchema).min(1, 'Add at least one option').max(30, 'Use 30 options or fewer').superRefine((list, ctx) => {
  const values = list.map((option) => option.value);
  if (new Set(values).size !== values.length) ctx.addIssue({ code: 'custom', message: 'Option values must be unique' });
});

const customFieldSchema = z.object({
  key: z.string().regex(/^[a-z][a-zA-Z0-9]{1,30}$/, 'Keys use camelCase letters and numbers, for example leadScore'),
  label: z.string().trim().min(1, 'Enter a label').max(40, 'Use 40 characters or fewer'),
  type: z.enum(CUSTOM_FIELD_TYPES),
  help: z.string().trim().max(200).optional(),
  required: z.boolean().optional(),
  list: z.boolean().optional(),
  search: z.boolean().optional(),
  filter: z.boolean().optional(),
  currency: z.string().regex(/^[A-Z]{3}$/, 'Use a 3-letter currency code such as INR').optional(),
  options: optionListSchema.optional(),
}).superRefine((field, ctx) => {
  const choice = field.type === 'select' || field.type === 'multiselect';
  if (choice && !field.options) ctx.addIssue({ code: 'custom', path: ['options'], message: 'Add the options people can choose' });
  if (field.filter && !choice && field.type !== 'boolean') ctx.addIssue({ code: 'custom', path: ['filter'], message: 'Only choice and yes/no fields can be filters' });
});

export const customizationSchema = z.object({
  fields: z.array(customFieldSchema).max(20, 'Use 20 custom fields or fewer'),
  options: z.record(z.string(), optionListSchema),
});

/** Checks a customization against the built-in module: unique keys that don't shadow built-in or system fields. */
export function customizationProblems(module: ModuleDef, customization: ModuleCustomization): string[] {
  const problems: string[] = [];
  const builtIn = new Set(module.fields.map((field) => field.key));
  const reserved = new Set<string>(SYSTEM_KEYS);
  const seen = new Set<string>();
  for (const field of customization.fields) {
    if (builtIn.has(field.key) || reserved.has(field.key)) problems.push(`fields: "${field.key}" is already used by a built-in field`);
    if (seen.has(field.key)) problems.push(`fields: "${field.key}" is used twice`);
    seen.add(field.key);
  }
  for (const key of Object.keys(customization.options)) {
    const field = module.fields.find((item) => item.key === key);
    if (!field || !isChoice(field)) problems.push(`options: ${key} is not a built-in choice field`);
  }
  return problems;
}

/** The module as one app sees it: built-in fields (with edited options) followed by its custom fields. */
export function effectiveModule(module: ModuleDef, customization: ModuleCustomization = EMPTY_CUSTOMIZATION): ModuleDef {
  const fields = module.fields.map((field) => {
    const edited = customization.options[field.key];
    if (!edited || !isChoice(field)) return field;
    if (field.type !== 'select' || field.defaultValue === undefined) return { ...field, options: edited };
    // Keep the default when it still exists, otherwise start new records at the first option.
    const kept = edited.some((option) => option.value === field.defaultValue);
    return { ...field, options: edited, defaultValue: kept ? field.defaultValue : edited[0]?.value };
  });
  return { ...module, fields: [...fields, ...customization.fields.map((field) => ({ ...field, custom: true }))] };
}
