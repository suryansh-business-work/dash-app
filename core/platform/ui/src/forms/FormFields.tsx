import Autocomplete from '@mui/material/Autocomplete';
import Checkbox from '@mui/material/Checkbox';
import FormControl from '@mui/material/FormControl';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormGroup from '@mui/material/FormGroup';
import FormHelperText from '@mui/material/FormHelperText';
import FormLabel from '@mui/material/FormLabel';
import InputAdornment from '@mui/material/InputAdornment';
import MenuItem from '@mui/material/MenuItem';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Switch from '@mui/material/Switch';
import TextField, { type TextFieldProps } from '@mui/material/TextField';
import { useId, useState, type ReactNode } from 'react';
import { currencySymbol } from '../format.ts';
import { fileList, type FormValue } from '../fields.ts';
import { t } from '../i18n/texts.ts';
import { ADD, useAdd } from '../records/addable.tsx';
import { FieldInput } from '../records/FieldInput.tsx';
import { FileInput } from '../records/FileInput.tsx';
import type { Field, FileValue } from '../types.ts';
import { useFormField, useFormScope } from './Form.tsx';
import { joinPhone, PhoneInput, splitPhone } from './PhoneInput.tsx';
import { StaffPicker } from './StaffPicker.tsx';
import { ColorField } from './ThemeInputs.tsx';

type Base = { name: string; label: string; hint?: string; required?: boolean; disabled?: boolean };
export type FormOption = { value: string; label: string; disabled?: boolean };

export type FormTextProps = Omit<TextFieldProps, 'name' | 'label' | 'value' | 'defaultValue' | 'onChange' | 'onBlur' | 'error' | 'helperText' | 'inputRef'> & {
  name: string;
  label?: ReactNode;
  /** One line under the field; a wrong value shows its message there instead. */
  hint?: ReactNode;
  /** Hears the new value, after the form. */
  onChange?: (value: string) => void;
};

/** Text, also on several lines (`multiline`). It takes what MUI's `TextField` takes. */
export function FormText({ name, hint, onChange, take, ...props }: FormTextProps & {
  /** Says whether a chosen value goes into the form; a list's "Add new" does not. */
  take?: (value: string) => boolean;
}) {
  const { value, error, onChange: set, ...input } = useFormField<string | number | null | undefined>(name);
  return (
    <TextField
      fullWidth {...props} {...input} value={value ?? ''} error={Boolean(error)} helperText={error ?? hint}
      onChange={(event) => { if (take?.(event.target.value) === false) return; set(event.target.value); onChange?.(event.target.value); }}
    />
  );
}

/** A number. The form holds the text as typed; `y.number()` and `rules.whole()` make it a number. */
export const FormNumber = (props: FormTextProps) => <FormText type="number" {...props} />;

/** An amount, with the currency in front (the organization's without `currency`); for `rules.money()`. */
export const FormMoney = ({ currency, ...props }: FormTextProps & { currency?: string }) => (
  <FormText {...props} slotProps={{ htmlInput: { inputMode: 'decimal' }, input: { startAdornment: <InputAdornment position="start">{currencySymbol(currency)}</InputAdornment> } }} />
);

export const FormPassword = (props: FormTextProps) => <FormText type="password" autoComplete="new-password" {...props} />;

type DateProps = FormTextProps & { min?: string; max?: string };
const dateInput = (type: 'date' | 'datetime-local' | 'time') => ({ min, max, ...props }: DateProps) => (
  <FormText type={type} {...props} slotProps={{ inputLabel: { shrink: true }, htmlInput: { min, max } }} />
);
/** A day, as `YYYY-MM-DD`. */
export const FormDate = dateInput('date');
/** A day and a time in the person's own zone, as `YYYY-MM-DDTHH:mm`. */
export const FormDateTime = dateInput('datetime-local');
/** A time, as `HH:mm`. */
export const FormTime = dateInput('time');

/** One of a few. `none` adds an empty choice with that text. */
export function FormSelect({ options = [], none, children, slotProps, ...props }: FormTextProps & { options?: readonly FormOption[]; none?: string }) {
  const { setValue } = useFormScope();
  const { add, form } = useAdd(options, (id) => { setValue(props.name, id, { shouldDirty: true, shouldValidate: true }); props.onChange?.(id); });
  return (
    <>
      <FormText
        select {...props} slotProps={none === undefined ? slotProps : { select: { displayEmpty: true }, inputLabel: { shrink: true } }}
        take={(value) => { if (value !== ADD) return true; add!.onClick(); return false; }}
      >
        {none !== undefined && <MenuItem value="">{none}</MenuItem>}
        {options.map((o) => <MenuItem key={o.value} value={o.value} disabled={o.disabled}>{o.label}</MenuItem>)}
        {children}
        {add && <MenuItem value={ADD}>{add.label}</MenuItem>}
      </FormText>
      {form}
    </>
  );
}

type ChoiceProps = Base & {
  options: readonly FormOption[];
  /** Several values (a list) instead of one. */
  multiple?: boolean;
  /** Takes what a person types, not only the options. */
  freeSolo?: boolean;
  placeholder?: string;
};

/** Choosing by typing: one value, or several. */
export function FormAutocomplete({ name, label, hint, required, disabled, options, multiple, freeSolo, placeholder }: ChoiceProps) {
  const { value, onChange, onBlur, inputRef, error } = useFormField<string | string[]>(name);
  return (
    <Autocomplete<string, boolean, false, boolean>
      multiple={multiple} freeSolo={freeSolo} disabled={disabled} fullWidth filterSelectedOptions={multiple}
      // What is typed but not entered yet counts too.
      autoSelect={freeSolo && multiple}
      options={options.map((o) => o.value)} value={value || null} onBlur={onBlur}
      getOptionLabel={(choice) => options.find((o) => o.value === choice)?.label ?? choice}
      getOptionDisabled={(choice) => Boolean(options.find((o) => o.value === choice)?.disabled)}
      onChange={(_, next) => onChange(next ?? '')}
      onInputChange={freeSolo && !multiple ? (_, next, reason) => { if (reason === 'input') onChange(next); } : undefined}
      renderInput={(params) => <TextField {...params} name={name} inputRef={inputRef} label={label} required={required} placeholder={placeholder} error={Boolean(error)} helperText={error ?? hint} />}
    />
  );
}

/** A list of words a person types. */
export const FormTags = ({ hint = t('Type and press Enter to add'), ...props }: Omit<ChoiceProps, 'options' | 'multiple' | 'freeSolo'>) => (
  <FormAutocomplete multiple freeSolo options={[]} hint={hint} {...props} />
);

type ToggleProps = Omit<Base, 'label' | 'required'> & { label: ReactNode; onChange?: (value: boolean) => void };

const toggle = (Control: typeof Switch | typeof Checkbox) => function Toggle({ name, label, hint, disabled, onChange }: ToggleProps) {
  const { value, error, onChange: set, onBlur, inputRef } = useFormField<boolean>(name);
  const id = useId();
  const help = error ?? hint;
  return (
    <FormControl error={Boolean(error)} disabled={disabled}>
      <FormControlLabel
        label={label}
        control={(
          <Control
            name={name} size="small" checked={Boolean(value)} onBlur={onBlur} onChange={(event) => { set(event.target.checked); onChange?.(event.target.checked); }}
            slotProps={{ input: { ref: inputRef, 'aria-invalid': Boolean(error), 'aria-describedby': help ? id : undefined } }}
          />
        )}
      />
      {help && <FormHelperText id={id} sx={{ mt: 0 }}>{help}</FormHelperText>}
    </FormControl>
  );
};
export const FormSwitch = toggle(Switch);
export const FormCheckbox = toggle(Checkbox);

/** A question with its choices under it. */
function Choices({ label, help, required, error, disabled, children }: Readonly<{ label: string; help?: string; required?: boolean; error?: string; disabled?: boolean; children: ReactNode }>) {
  const id = useId();
  return (
    <FormControl component="fieldset" error={Boolean(error)} disabled={disabled} required={required} aria-describedby={help ? id : undefined}>
      <FormLabel component="legend">{label}</FormLabel>
      {children}
      {help && <FormHelperText id={id} sx={{ mx: 0 }}>{help}</FormHelperText>}
    </FormControl>
  );
}

type ChoicesProps = Base & { options: readonly FormOption[]; row?: boolean };

/** Ticks for a list of values. */
export function FormCheckboxes({ name, label, hint, required, disabled, options, row = true }: ChoicesProps) {
  const { value, onChange, onBlur, inputRef, error } = useFormField<string[]>(name);
  return (
    <Choices label={label} help={error ?? hint} required={required} error={error} disabled={disabled}>
      <FormGroup row={row} onBlur={onBlur}>
        {options.map((o, index) => (
          <FormControlLabel
            key={o.value} label={o.label} disabled={o.disabled}
            control={(
              <Checkbox
                name={name} size="small" checked={value.includes(o.value)} slotProps={{ input: { ref: index === 0 ? inputRef : undefined, 'aria-invalid': Boolean(error) } }}
                onChange={(event) => onChange(event.target.checked ? [...value, o.value] : value.filter((v) => v !== o.value))}
              />
            )}
          />
        ))}
      </FormGroup>
    </Choices>
  );
}

/** One of a few, all of them in sight. */
export function FormRadio({ name, label, hint, required, disabled, options, row, onChange }: ChoicesProps & { onChange?: (value: string) => void }) {
  const { value, onChange: set, onBlur, inputRef, error } = useFormField<string>(name);
  return (
    <Choices label={label} help={error ?? hint} required={required} error={error} disabled={disabled}>
      <RadioGroup name={name} row={row} value={value} onBlur={onBlur} onChange={(_, next) => { set(next); onChange?.(next); }}>
        {options.map((o, index) => (
          <FormControlLabel key={o.value} value={o.value} label={o.label} disabled={o.disabled} control={<Radio size="small" slotProps={{ input: { ref: index === 0 ? inputRef : undefined } }} />} />
        ))}
      </RadioGroup>
    </Choices>
  );
}

/** A phone number with its country; the form holds the whole of it (`+91 98765 43210`). */
export function FormPhone({ name, label, hint, required, disabled }: Base) {
  const { value, onChange, error, ...input } = useFormField<string>(name);
  // What was typed, while it is still what the form holds: the spaces, and a country chosen before any digit.
  const [typed, setTyped] = useState(() => splitPhone(value));
  const { dial, number } = joinPhone(typed.dial, typed.number) === value ? typed : splitPhone(value);
  return (
    <PhoneInput
      {...input} label={label} required={required} disabled={disabled} value={number} dial={dial} error={Boolean(error)} helperText={error ?? hint}
      onChange={(nextNumber, nextDial) => { setTyped({ dial: nextDial, number: nextNumber }); onChange(joinPhone(nextDial, nextNumber)); }}
    />
  );
}

export function FormColor({ name, ...props }: Base) {
  return <ColorField {...props} {...useFormField<string>(name)} />;
}

/** Someone of the organization; the form holds their email ('' for nobody). */
export function FormStaff({ name, label, hint, required, disabled }: Base) {
  const { value, onChange, error, ...input } = useFormField<string>(name);
  return <StaffPicker {...input} label={label} required={required} disabled={disabled} value={value || null} onChange={(member) => onChange(member?.email ?? '')} error={Boolean(error)} helperText={error ?? hint} />;
}

/** Files, uploaded as soon as they are chosen; the form holds them as a list. */
export function FormFile({ name, label, hint, required, accept, maxSizeMb, multiple }: Base & Pick<Field, 'accept' | 'maxSizeMb' | 'multiple'>) {
  const { value, onChange, error, inputRef } = useFormField<FileValue[]>(name);
  return <FileInput field={{ key: name, type: 'file', label, required, accept, maxSizeMb, multiple }} files={fileList(value)} onChange={onChange} label={label} help={hint ?? ''} error={error} inputRef={inputRef} />;
}

/** The input of a module's field (`records/recordSchema.ts` checks it). */
export function FormRecordInput({ field, name = field.key, ...props }: Readonly<{ field: Field; name?: string } & Pick<Parameters<typeof FieldInput>[0], 'org' | 'module' | 'link'>>) {
  const { value, ...input } = useFormField<FormValue | undefined>(name);
  return <FieldInput field={field} value={value ?? ''} {...props} {...input} />;
}

