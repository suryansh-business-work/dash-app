/** Adds or changes an entry of a setup list; its fields come from `lists.ts`. */
import { FormAutocomplete, FormDialog, FormMoney, FormNumber, FormSwitch, FormText, FormTime, useSchemaForm, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import { More } from '../common.tsx';
import { isNamed, saveEntry, schemaOf, startOf, type Entry, type Field, type List, type Sources } from './lists.ts';

const WIDE = new Set(['area', 'switch']);

function Input({ field: f, choices, kept }: Readonly<{ field: Field; choices: Sources; kept: string }>) {
  const props = { name: f.key, label: f.label, hint: f.hint, required: !!f.required };
  switch (f.holds) {
    case 'money': return <FormMoney {...props} />;
    case 'whole': return <FormNumber {...props} />;
    case 'days': return <FormNumber {...props} slotProps={{ htmlInput: { step: 0.5, min: 0 } }} />;
    case 'time': return <FormTime {...props} />;
    case 'switch': return <FormSwitch {...props} />;
    case 'pick': return <FormAutocomplete {...props} options={choices(f.from!, kept)} />;
    default: return <FormText {...props} multiline={f.holds === 'area'} minRows={f.holds === 'area' ? 2 : undefined} />;
  }
}

type Props = Readonly<{ org: string; list: List; entry: Entry | null; choices: Sources; onClose: () => void; onDone: () => void }>;

export function EntryDialog({ org, list, entry, choices, onClose, onDone }: Props) {
  const start = startOf(list, entry);
  const named = isNamed(list.kind);
  const form = useSchemaForm(schemaOf(list), {
    defaultValues: start,
    onSubmit: async ({ name, active, ...values }: Record<string, unknown>) => {
      await saveEntry(org, list.kind, entry, { name: String(name ?? ''), active: active === true, values });
      onDone();
    },
  });
  const hasActive = list.kind !== 'employment-type';
  // A short form shows all it asks; a long one starts with what it cannot be saved without.
  const short = list.fields.length + Number(named) + Number(hasActive) < 6;
  const first = short ? list.fields : list.fields.filter((f) => f.required);
  const rest = list.fields.filter((f) => !first.includes(f));
  const grid = (fields: readonly Field[]) => (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: 'repeat(2, minmax(0, 1fr))' }, gap: 2 }}>
      {fields.map((f) => (
        <Box key={f.key} sx={WIDE.has(f.holds) ? { gridColumn: '1 / -1' } : undefined}><Input field={f} choices={choices} kept={String(start[f.key])} /></Box>
      ))}
    </Box>
  );
  const active = hasActive && <FormSwitch name="active" label="In use" hint="Off: it stays where it is set and is not offered for anything new." />;
  return (
    <FormDialog title={entry ? `Edit ${entry.name}` : `New ${list.one}`} submitLabel="Save" busyLabel="Saving…" maxWidth="md" form={form} onClose={onClose}>
      {named && <FormText name="name" label="Name" required autoFocus={!entry} />}
      {first.length > 0 && grid(first)}
      {short ? active : <More title={t('More options')}>{grid(rest)}{active}</More>}
    </FormDialog>
  );
}
