import { useContext, useState } from 'react';
import { PortalContext } from '../context.ts';
import { t } from '../i18n/texts.ts';

import type { FormOption } from '../forms/FormFields.tsx';
import { QuickAdd } from './QuickAdd.tsx';

/** The value of the last entry of a list, which makes what is missing instead of being chosen. */
export const ADD = '+add';

type Source = { module: string; preset: Record<string, string> };
const sources = new WeakMap<readonly FormOption[], Source>();
/** Filters a new record can be given, so that it shows up in the list it was added from. */
const PRESET = new Set(['active', 'kind', 'branch']);

/**
 * Remembers which module a list of choices holds, so that `FormSelect` and `Picker` can offer to add to it. Not for a
 * list narrowed in a way a new record would not meet (only published events, only free units).
 */
export function addableList(options: FormOption[], module: string, filters: Record<string, string>): FormOption[] {
  const entries = Object.entries(filters);
  if (entries.every(([key]) => PRESET.has(key))) sources.set(options, { module, preset: Object.fromEntries(entries.map(([key, value]) => [key, String(value)])) });
  return options;
}

/** The "Add new" of a list of records: its label, what opens the short form, and the form while it is open. */
export function useAdd(options: readonly FormOption[], onAdded: (id: string) => void) {
  const portal = useContext(PortalContext);
  const [open, setOpen] = useState(false);
  const source = sources.get(options);
  const module = portal?.definition.modules.find((m) => m.id === source?.module);
  if (!portal || !source || !module || module.writes === 'extension') return { add: undefined, form: null };
  return {
    add: { label: t('+ Add new {{record}}', { record: module.singular.toLowerCase() }), onClick: () => setOpen(true) },
    form: open && (
      <QuickAdd
        org={portal.org.slug} module={module} preset={source.preset} onClose={() => setOpen(false)}
        onAdded={(made) => { setOpen(false); onAdded(made.id); }}
      />
    ),
  };
}
