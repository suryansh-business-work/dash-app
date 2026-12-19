import { Autocomplete, Chip, FormControlLabel, FormHelperText, InputAdornment, MenuItem, Stack, Switch, TextField } from '@mui/material';
import { DatePicker } from '@mui/x-date-pickers/DatePicker';
import { DateTimePicker } from '@mui/x-date-pickers/DateTimePicker';
import { format, isValid } from 'date-fns';
import type { Ref } from 'react';
import { optionLabel, type ModuleField } from '../../../server/portals/types.ts';
import { isoToDate } from '../../dates.tsx';
import type { FormValue, SecretView } from './api.ts';

type Props = Readonly<{ field: ModuleField; value: FormValue; onChange: (value: FormValue) => void; error?: string; saved?: SecretView; inputRef?: Ref<any> }>;

const TEXT_TYPE: Partial<Record<ModuleField['type'], string>> = { email: 'email', url: 'url', phone: 'tel', secret: 'password' };

function currencySymbol(code = 'INR'): string {
  return new Intl.NumberFormat(undefined, { style: 'currency', currency: code }).formatToParts(0).find((part) => part.type === 'currency')?.value ?? code;
}

/** One form control for a module field, chosen by its type. Dates use MUI X pickers (standards/UI_UX.md). */
export function FieldInput({ field, value, onChange, error, saved, inputRef }: Props) {
  const label = field.required ? field.label : `${field.label} (optional)`;
  let help = field.help ?? '';
  if (saved?.saved) help = `Saved (${saved.hint}). Leave blank to keep it. ${help}`;
  const text = typeof value === 'string' ? value : '';
  const list = Array.isArray(value) ? value : [];

  if (field.type === 'boolean') {
    return (
      <Stack>
        <FormControlLabel control={<Switch checked={value === true} onChange={(event) => onChange(event.target.checked)} slotProps={{ input: { ref: inputRef } }} />} label={field.label} sx={{ minHeight: 44 }} />
        {help && <FormHelperText sx={{ mt: -0.5 }}>{help}</FormHelperText>}
      </Stack>
    );
  }
  if (field.type === 'date' || field.type === 'datetime') {
    const Picker = field.type === 'date' ? DatePicker : DateTimePicker;
    return (
      <Picker
        inputRef={inputRef} label={label} value={text ? (field.type === 'date' ? isoToDate(text) : new Date(text)) : null}
        onChange={(date: Date | null) => {
          if (!date) onChange('');
          else if (!isValid(date)) onChange('invalid');
          else onChange(field.type === 'date' ? format(date, 'yyyy-MM-dd') : date.toISOString());
        }}
        slotProps={{ field: { clearable: !field.required }, textField: { size: 'small', fullWidth: true, error: !!error, helperText: error ?? help } }}
      />
    );
  }
  if (field.type === 'multiselect' || field.type === 'tags') {
    const choices = field.type === 'multiselect' ? (field.options ?? []).map((option) => option.value) : [];
    return (
      <Autocomplete
        multiple freeSolo={field.type === 'tags'} options={choices} value={list} size="small"
        onChange={(_, next) => onChange(next.map(String))} getOptionLabel={(option) => optionLabel(field, option)}
        renderValue={(selected, getItemProps) => selected.map((option, index) => <Chip size="small" label={optionLabel(field, option)} {...getItemProps({ index })} key={option} />)}
        renderInput={(params) => <TextField {...params} inputRef={inputRef} label={label} error={!!error} helperText={error ?? (help || (field.type === 'tags' ? 'Type and press Enter to add' : ''))} />}
      />
    );
  }
  const numeric = field.type === 'number' || field.type === 'currency';
  return (
    <TextField
      label={label} inputRef={inputRef} value={text} onChange={(event) => onChange(event.target.value)} fullWidth
      select={field.type === 'select'} type={TEXT_TYPE[field.type] ?? 'text'} multiline={field.type === 'longtext'} minRows={field.type === 'longtext' ? 3 : undefined}
      error={!!error} helperText={error ?? help} autoComplete="off"
      slotProps={{
        htmlInput: { inputMode: numeric ? 'decimal' : undefined, spellCheck: field.type === 'longtext' },
        input: field.type === 'currency' ? { startAdornment: <InputAdornment position="start">{currencySymbol(field.currency)}</InputAdornment> } : undefined,
      }}
    >
      {field.type === 'select' && !field.required && <MenuItem value=""><em>None</em></MenuItem>}
      {field.type === 'select' && (field.options ?? []).map((option) => <MenuItem key={option.value} value={option.value}>{option.label}</MenuItem>)}
    </TextField>
  );
}
