import { useMemo } from 'react';
import { usePortal } from './context.ts';
import { setOrgCurrency } from './format.ts';
import type { Field, FieldOption, OrgSetup, PortalDefinition } from './types.ts';

/** The currency of an organization that chose none (the engine's `DEFAULT_CURRENCY`). */
export const DEFAULT_CURRENCY = 'INR';

/**
 * The definition as an organization uses it: fields with an `optionList` get its options (the field's own first),
 * from the organization's list or else the definition's, rupee fields take the organization's currency, and the fields
 * it added itself come after a module's own.
 */
export function withSetup(definition: PortalDefinition, setup: OrgSetup | null | undefined): PortalDefinition {
  const lists = new Map<string, FieldOption[]>((definition.optionLists ?? []).map((list) => [list.id, setup?.lists[list.id] ?? list.options]));
  const currency = setup?.currency ?? DEFAULT_CURRENCY;
  const own = (field: Field): Field => {
    if (field.optionList) return { ...field, options: [...(field.options ?? []), ...(lists.get(field.optionList) ?? [])] };
    return field.currency === DEFAULT_CURRENCY ? { ...field, currency } : field;
  };
  return { ...definition, modules: definition.modules.map((module) => ({ ...module, fields: [...module.fields, ...(setup?.fields?.[module.id] ?? [])].map(own) })) };
}

/** Amounts without a currency of their own show in the open organization's (one organization is open at a time). */
export function applySetup(setup: OrgSetup | null | undefined): void {
  setOrgCurrency(setup?.currency ?? DEFAULT_CURRENCY);
}

/** The options a form offers: the ones the organization shows, and a hidden one the record already has. */
export function offered(field: Field, current: readonly string[] = []): FieldOption[] {
  return (field.options ?? []).filter((option) => !option.hidden || current.includes(option.value));
}

/** A field's choices as the open organization has them, for pages that are not built from the definition. */
export type Choices = {
  options: FieldOption[];
  /** The name of a stored value (the value itself when the organization does not know it; '' for none). */
  label: (value: unknown) => string;
  /** The choices a form offers, with the one it already has. */
  offered: (current?: string) => FieldOption[];
  /** What a new form starts with: `preferred` while the organization offers it, else its first choice. */
  initial: (preferred: string) => string;
};

export function useChoices(module: string, field: string): Choices {
  const found = usePortal().definition.modules.find((m) => m.id === module)?.fields.find((f) => f.key === field);
  return useMemo(() => {
    const options = found?.options ?? [];
    const shown = (current = '') => options.filter((o) => !o.hidden || o.value === current);
    return {
      options,
      label: (value) => options.find((o) => o.value === value)?.label ?? (typeof value === 'string' ? value : ''),
      offered: shown,
      initial: (preferred) => (shown().find((o) => o.value === preferred) ?? shown()[0])?.value ?? preferred,
    };
  }, [found]);
}
