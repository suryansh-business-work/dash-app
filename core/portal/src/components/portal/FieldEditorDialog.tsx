import { Alert, Box, Button, Checkbox, FormControlLabel, MenuItem, Stack, TextField } from '@mui/material';
import { useState } from 'react';
import { CUSTOM_FIELD_TYPES, isChoice, type FieldOption, type FieldType, type ModuleField } from '../../../server/portals/types.ts';
import { OptionsEditor } from './OptionsEditor.tsx';
import { FormDrawer } from '../FormDrawer.tsx';
import { MoreFields } from '../MoreFields.tsx';

const TYPE_LABEL: Record<FieldType, string> = {
  text: 'Text', longtext: 'Long text', email: 'Email', phone: 'Phone', url: 'URL', number: 'Number', currency: 'Amount (currency)',
  date: 'Date', datetime: 'Date and time', select: 'Choice (one)', multiselect: 'Choice (several)', tags: 'Tags', boolean: 'Yes / no', secret: 'Secret',
};

/** camelCase key from a label: "Lead score" → "leadScore". */
function keyFrom(label: string): string {
  const words = label.normalize('NFKD').replaceAll(/[^A-Za-z0-9 ]/g, '').trim().split(/\s+/).filter(Boolean);
  const key = words.map((word, i) => (i === 0 ? word.toLowerCase() : word[0]?.toUpperCase() + word.slice(1).toLowerCase())).join('');
  return /^[a-z]/.test(key) ? key.slice(0, 31) : `field${key}`.slice(0, 31);
}

const EMPTY: ModuleField = { key: '', label: '', type: 'text', list: true };

type Props = Readonly<{
  /** A custom field to edit, a built-in choice field (options only), or null for a new custom field. */
  field: ModuleField | null; builtIn: boolean; takenKeys: string[];
  onSave: (field: ModuleField) => void; onClose: () => void;
}>;

export function FieldEditorDialog({ field, builtIn, takenKeys, onSave, onClose }: Props) {
  const [draft, setDraft] = useState<ModuleField>(field ?? EMPTY);
  const [keyEdited, setKeyEdited] = useState(!!field);
  const [error, setError] = useState<string | null>(null);
  const set = (patch: Partial<ModuleField>) => setDraft((current) => ({ ...current, ...patch }));
  const choice = isChoice(draft);

  const submit = () => {
    if (!builtIn) {
      if (!draft.label.trim()) return setError('Enter a label');
      if (!/^[a-z][a-zA-Z0-9]{1,30}$/.test(draft.key)) return setError('Keys use camelCase letters and numbers, for example leadScore');
      if (!field && takenKeys.includes(draft.key)) return setError(`"${draft.key}" is already used`);
    }
    if (choice && !draft.options?.length) return setError('Add at least one option');
    const filterable = choice || draft.type === 'boolean';
    onSave({ ...draft, label: draft.label.trim(), filter: filterable ? draft.filter : undefined, options: choice ? draft.options : undefined });
  };

  return (
    <FormDrawer
      title={builtIn ? `${draft.label} options` : field ? `Edit ${field.label}` : 'Add a field'} onClose={onClose} onSubmit={(event) => { event.preventDefault(); submit(); }}
      changed={JSON.stringify(draft) !== JSON.stringify(field ?? EMPTY)}
      actions={<Button type="submit" variant="contained">Done</Button>}
    >
      <Stack spacing={2.5}>
        {!builtIn && (
          <>
            <TextField label="Label" value={draft.label} autoFocus onChange={(event) => set({ label: event.target.value, ...(keyEdited ? {} : { key: keyFrom(event.target.value) }) })} />
            <TextField label="Key" value={draft.key} disabled={!!field} onChange={(event) => { setKeyEdited(true); set({ key: event.target.value }); }}
              helperText={field ? 'Keys cannot change; records store values under this key.' : 'Where values are stored. Cannot change later.'} />
            <TextField select label="Type" value={draft.type} disabled={!!field} onChange={(event) => set({ type: event.target.value as FieldType, options: isChoice({ ...draft, type: event.target.value as FieldType }) ? (draft.options ?? []) : undefined })}>
              {CUSTOM_FIELD_TYPES.map((type) => <MenuItem key={type} value={type}>{TYPE_LABEL[type]}</MenuItem>)}
            </TextField>
          </>
        )}
        {choice && <OptionsEditor options={draft.options ?? []} onChange={(options: FieldOption[]) => set({ options })} />}
        {!builtIn && (
          <MoreFields title="More options">
            <TextField label="Help text (optional)" value={draft.help ?? ''} onChange={(event) => set({ help: event.target.value || undefined })} />
            <Box sx={{ display: 'flex', flexWrap: 'wrap', columnGap: 2 }}>
              {draft.type !== 'boolean' && <FormControlLabel control={<Checkbox checked={!!draft.required} onChange={(e) => set({ required: e.target.checked })} />} label="Required" />}
              <FormControlLabel control={<Checkbox checked={!!draft.list} onChange={(e) => set({ list: e.target.checked })} />} label="Show in table" />
              {['text', 'longtext', 'email', 'phone', 'tags'].includes(draft.type) && <FormControlLabel control={<Checkbox checked={!!draft.search} onChange={(e) => set({ search: e.target.checked })} />} label="Searchable" />}
              {(choice || draft.type === 'boolean') && <FormControlLabel control={<Checkbox checked={!!draft.filter} onChange={(e) => set({ filter: e.target.checked })} />} label="Filter" />}
            </Box>
          </MoreFields>
        )}
        {error && <Alert severity="error">{error}</Alert>}
      </Stack>
    </FormDrawer>
  );
}
