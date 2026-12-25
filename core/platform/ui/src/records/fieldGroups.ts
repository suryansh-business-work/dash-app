import { t } from '../i18n/texts.ts';
import type { Field } from '../types.ts';

/** Fewer fields than this stay together: an accordion would hide more than it helps. */
const SHORT = 6;

export type FieldGroup = { id: string; title: string; fields: Field[] };

const GROUPS: { id: string; title: () => string; has: (field: Field) => boolean }[] = [
  { id: 'contact', title: () => t('Contact and address'), has: (f) => f.type === 'email' || f.type === 'phone' || f.type === 'url' || /address|city|area|locality|state|country|pincode|location/i.test(f.key) },
  { id: 'money', title: () => t('Money'), has: (f) => f.type === 'currency' || /percent|gst|tax|price|amount/i.test(f.key) },
  { id: 'dates', title: () => t('Dates'), has: (f) => f.type === 'date' || f.type === 'datetime' },
  { id: 'notes', title: () => t('Notes and files'), has: (f) => f.type === 'longtext' || f.type === 'file' },
  { id: 'other', title: () => t('Other details'), has: () => true },
];

/**
 * What a record form shows at once (the title and the required fields) and the rest, by kind. A short form shows all
 * of its fields; one that requires nothing starts with its title and its list columns.
 */
export function fieldGroups(fields: readonly Field[], titleField: string): { first: Field[]; groups: FieldGroup[] } {
  if (fields.length <= SHORT) return { first: [...fields], groups: [] };
  const first = fields.filter((f) => f.required || f.key === titleField);
  const rest = fields.filter((f) => !first.includes(f));
  const groups = GROUPS.map(({ id, title }) => ({ id, title: title(), fields: [] as Field[] }));
  for (const field of rest) groups[GROUPS.findIndex((g) => g.has(field))]!.fields.push(field);
  // A group of one is no group: it joins the other details.
  const other = groups[groups.length - 1]!;
  for (const group of groups.slice(0, -1)) if (group.fields.length === 1) other.fields.push(...group.fields.splice(0));
  other.fields.sort((a, b) => rest.indexOf(a) - rest.indexOf(b));
  return { first, groups: groups.filter((g) => g.fields.length > 0) };
}
