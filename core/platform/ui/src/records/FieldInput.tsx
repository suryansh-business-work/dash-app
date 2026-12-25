import Autocomplete from '@mui/material/Autocomplete';
import Chip from '@mui/material/Chip';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormHelperText from '@mui/material/FormHelperText';
import InputAdornment from '@mui/material/InputAdornment';
import FormControl from '@mui/material/FormControl';
import FormLabel from '@mui/material/FormLabel';
import MenuItem from '@mui/material/MenuItem';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import { useId, type FocusEventHandler, type Ref } from 'react';
import { t } from '../i18n/texts.ts';
import { fileList, maxTextLength, type FormValue } from '../fields.ts';
import { currencySymbol, optionLabel } from '../format.ts';
import { offered } from '../setup.ts';
import type { Field, FieldType, RefLink } from '../types.ts';
import { FileInput } from './FileInput.tsx';
import { RefPicker } from './RefPicker.tsx';

type Props = Readonly<{
  field: Field; value: FormValue; onChange: (value: FormValue) => void; error?: string;
  /** The organization and module of the record, for ref pickers and uploads (default: the open organization). */
  org?: string; module?: string;
  /** The linked record of a ref field, from the record's `refs`, so the picker can show its title. */
  link?: RefLink;
  /** What a form wires to its inputs. */
  name?: string; inputRef?: Ref<any>; onBlur?: FocusEventHandler;
}>;

const INPUT_TYPE: Partial<Record<FieldType, string>> = { email: 'email', url: 'url', phone: 'tel', date: 'date', datetime: 'datetime-local' };
const maxLength = (field: Field): number | undefined =>
  (field.type === 'phone' ? 30 : ['text', 'email', 'url', 'longtext'].includes(field.type) ? maxTextLength(field) : undefined);

/** One form control for a field, chosen by its type. Dates use the browser's own date inputs. */
export function FieldInput({ field, value, onChange, error, org, module, link, ...input }: Props) {
  const id = useId();
  const label = field.required ? field.label : t('{{field}} (optional)', { field: field.label });
  const help = error ?? field.help ?? '';
  const text = typeof value === 'string' ? value : '';
  const list = Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];

  if (field.type === 'ref') {
    return <RefPicker field={field} value={text} onChange={onChange} label={label} help={help} error={error} org={org} link={link} {...input} />;
  }

  if (field.type === 'file') {
    return <FileInput field={field} files={fileList(value)} onChange={onChange} label={label} help={help} error={error} org={org} module={module} inputRef={input.inputRef} />;
  }

  if (field.type === 'boolean') {
    return (
      <Stack>
        <FormControlLabel control={<Switch name={input.name} size="small" checked={value === true} onBlur={input.onBlur} onChange={(event) => onChange(event.target.checked)} slotProps={{ input: { ref: input.inputRef, 'aria-describedby': help ? id : undefined } }} />} label={field.label} />
        {help && <FormHelperText id={id} error={!!error} sx={{ mt: 0 }}>{help}</FormHelperText>}
      </Stack>
    );
  }

  if (field.type === 'select' && field.radio) {
    const choices = [...offered(field, [text]), ...(field.required ? [] : [{ value: '', label: t('None') }])];
    return (
      <FormControl error={!!error}>
        <FormLabel id={id}>{label}</FormLabel>
        <RadioGroup row name={input.name} value={text} aria-labelledby={id} onBlur={input.onBlur} onChange={(_, next) => onChange(next)}>
          {choices.map((option, index) => (
            <FormControlLabel key={option.value} value={option.value} label={option.label} control={<Radio size="small" slotProps={{ input: { ref: index === 0 ? input.inputRef : undefined } }} />} />
          ))}
        </RadioGroup>
        {help && <FormHelperText sx={{ mx: 0 }}>{help}</FormHelperText>}
      </FormControl>
    );
  }

  if (field.type === 'multiselect' || field.type === 'tags') {
    const choices = field.type === 'multiselect' ? offered(field, list).map((option) => option.value) : [];
    return (
      <Autocomplete
        multiple freeSolo={field.type === 'tags'} options={choices} value={list} size="small" filterSelectedOptions onBlur={input.onBlur}
        onChange={(_, next) => onChange(next.map(String))} getOptionLabel={(option) => optionLabel(field, option)}
        renderValue={(selected, getItemProps) => selected.map((option, index) => <Chip label={optionLabel(field, option)} {...getItemProps({ index })} key={option} />)}
        renderInput={(params) => (
          <TextField {...params} name={input.name} inputRef={input.inputRef} label={label} error={!!error} helperText={help || (field.type === 'tags' ? t('Type and press Enter to add') : '')} />
        )}
      />
    );
  }

  const numeric = field.type === 'number' || field.type === 'currency';
  const dateLike = field.type === 'date' || field.type === 'datetime';
  return (
    <TextField
      {...input} label={label} value={text} onChange={(event) => onChange(event.target.value)} fullWidth autoComplete="off"
      select={field.type === 'select'} type={INPUT_TYPE[field.type] ?? 'text'}
      multiline={field.type === 'longtext'} minRows={field.type === 'longtext' ? 3 : undefined}
      required={field.required} error={!!error} helperText={help}
      slotProps={{
        htmlInput: { inputMode: numeric ? 'decimal' : undefined, maxLength: maxLength(field), 'aria-required': field.required || undefined },
        inputLabel: dateLike ? { shrink: true } : undefined,
        input: field.type === 'currency' ? { startAdornment: <InputAdornment position="start">{currencySymbol(field.currency)}</InputAdornment> } : undefined,
      }}
    >
      {field.type === 'select' && !field.required && <MenuItem value=""><em>{t('None')}</em></MenuItem>}
      {field.type === 'select' && offered(field, [text]).map((option) => <MenuItem key={option.value} value={option.value}>{option.label}</MenuItem>)}
    </TextField>
  );
}
