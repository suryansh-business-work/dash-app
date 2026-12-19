import { FormControlLabel, MenuItem, Switch, TextField } from '@mui/material';
import { Controller, type Control, type FieldErrors } from 'react-hook-form';
import { isSecret, type FieldSpec } from '../../../server/catalog/index.ts';
import type { EnvView } from '../../../server/integrations.ts';
import { monoFont } from '../../theme.ts';
import { RecordsEditor } from './RecordsEditor.tsx';

type Props = Readonly<{
  fields: FieldSpec[];
  control: Control<Record<string, string>>;
  errors: FieldErrors<Record<string, string>>;
  saved: EnvView | undefined;
  /** App overrides: the inherited global value shown as a placeholder; blank fields inherit it. */
  inherited?: EnvView;
}>;

/** Renders form fields from catalog field specs. */
export function DynamicFields({ fields, control, errors, saved, inherited }: Props) {
  return (
    <>
      {fields.map((field) => (
        <Controller
          key={field.key}
          name={field.key}
          control={control}
          render={({ field: { ref, ...input } }) => {
            const error = errors[field.key]?.message;
            if (field.type === 'records') {
              return <RecordsEditor label={field.label} help={field.help} value={input.value} onChange={input.onChange} error={error} groupRef={ref} />;
            }
            if (field.type === 'boolean') {
              return (
                <FormControlLabel
                  control={<Switch checked={input.value === 'true'} onChange={(event) => input.onChange(event.target.checked ? 'true' : 'false')} slotProps={{ input: { ref } }} />}
                  label={field.label} sx={{ minHeight: 44 }}
                />
              );
            }
            const secretInfo = isSecret(field) ? saved?.secrets[field.key] : undefined;
            const inheritedValue = inherited && !isSecret(field) ? inherited.values[field.key] : undefined;
            const inheritedSecret = inherited && isSecret(field) && inherited.secrets[field.key]?.saved;
            let help = field.help;
            if (secretInfo?.saved) help = `Saved (${secretInfo.hint}). Leave blank to keep it. ${field.help}`;
            else if (inheritedSecret) help = `Blank uses the global secret (${inherited.secrets[field.key]?.hint}). ${field.help}`;
            else if (inheritedValue) help = `Blank uses the global value. ${field.help}`;
            const multiline = field.type === 'multiline-secret';
            const label = field.required || inherited ? field.label : `${field.label} (optional)`;
            return (
              <TextField
                {...input}
                inputRef={ref}
                select={field.type === 'select'}
                label={label}
                placeholder={inheritedValue || field.placeholder}
                type={field.type === 'secret' ? 'password' : 'text'}
                multiline={multiline}
                minRows={multiline ? 3 : undefined}
                maxRows={6}
                autoComplete="off"
                error={!!error}
                helperText={error ?? help}
                sx={{ gridColumn: multiline ? '1 / -1' : undefined }}
                slotProps={{ htmlInput: { spellCheck: false, style: multiline ? { fontFamily: monoFont, fontSize: 13 } : undefined } }}
              >
                {field.type === 'select' && (field.options ?? []).map((option) => <MenuItem key={option.value} value={option.value}>{option.label}</MenuItem>)}
              </TextField>
            );
          }}
        />
      ))}
    </>
  );
}
