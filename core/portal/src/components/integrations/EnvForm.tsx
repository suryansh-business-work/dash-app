import { Alert, Box, Button, Stack } from '@mui/material';
import { useEffect, useState } from 'react';
import { useForm } from 'react-hook-form';
import { fieldsFor, isSecret, type EnvKey, type IntegrationDef } from '../../../server/catalog/index.ts';
import type { IntegrationState } from '../../../server/integrations.ts';
import { api } from '../../api.ts';
import { checkWith } from '../../forms/check.ts';
import { integrationForm } from '../../forms/integration.ts';
import { fieldErrors } from '../login/submitError.ts';
import { basePath, ENV_LABEL, initialValues, type Target } from './api.ts';
import { DynamicFields } from './DynamicFields.tsx';

type Props = Readonly<{ def: IntegrationDef; target: Target; state: IntegrationState; env: EnvKey; onChange: (state: IntegrationState) => void; onDirty?: (dirty: boolean) => void }>;

/** The settings form for one environment of one integration. */
export function EnvForm({ def, target, state, env, onChange, onDirty }: Props) {
  const override = target.scope === 'app';
  const fields = fieldsFor(def, target.scope);
  const saved = state.envs[env];
  const inherited = override ? state.global?.envs[env] : undefined;
  const [status, setStatus] = useState<{ ok: boolean; message: string } | null>(null);
  const { control, handleSubmit, setError, reset, setValue, formState: { errors, isSubmitting, isDirty } } = useForm<Record<string, string>>({
    resolver: checkWith(integrationForm(def, target.scope, override)),
    values: initialValues(def, fields, saved, override),
  });

  useEffect(() => {
    onDirty?.(isDirty);
    return () => onDirty?.(false);
  }, [isDirty, onDirty]);

  const save = handleSubmit(async (values) => {
    setStatus(null);
    try {
      const next = await api<IntegrationState>(`${basePath(target, def.id)}/env/${env}`, { method: 'PUT', body: values });
      onChange(next);
      reset({ ...values, ...Object.fromEntries(fields.filter(isSecret).map((f) => [f.key, ''])) });
      setStatus({ ok: true, message: `${ENV_LABEL[env]} settings saved and encrypted. Run a connection test to confirm.` });
    } catch (error) {
      if (!fieldErrors(error, fields.map((field) => field.key), setError)) setStatus({ ok: false, message: error instanceof Error ? error.message : 'Save failed' });
    }
  });

  const copyFromStaging = () => {
    const staging = state.envs.staging;
    if (!staging) return;
    for (const field of fields.filter((f) => !isSecret(f))) setValue(field.key, staging.values[field.key] ?? '', { shouldDirty: true });
    setStatus({ ok: true, message: 'Copied staging values (not secrets). Enter production secrets, then save.' });
  };

  const clear = async () => {
    if (!window.confirm(`Delete the ${ENV_LABEL[env].toLowerCase()} settings for ${def.name}${override ? ' in this app' : ''}?`)) return;
    onChange(await api<IntegrationState>(`${basePath(target, def.id)}/env/${env}`, { method: 'DELETE' }));
    setStatus(null);
  };

  return (
    <form onSubmit={(event) => void save(event)} noValidate>
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 2, alignItems: 'start' }}>
        <DynamicFields fields={fields} control={control} errors={errors} saved={saved} inherited={inherited} />
      </Box>
      {status && <Alert severity={status.ok ? 'success' : 'error'} sx={{ mt: 1.5 }}>{status.message}</Alert>}
      <Stack direction="row" spacing={1} sx={{ mt: 2, flexWrap: 'wrap', gap: 1 }}>
        <Button type="submit" variant="contained" disabled={isSubmitting || (!isDirty && saved?.configured)}>{isSubmitting ? 'Saving…' : `Save ${ENV_LABEL[env].toLowerCase()}`}</Button>
        {env === 'production' && state.envs.staging?.configured && <Button variant="outlined" onClick={copyFromStaging}>Copy from staging</Button>}
        <Box sx={{ flexGrow: 1 }} />
        {saved?.configured && <Button color="error" onClick={() => void clear()}>Delete {ENV_LABEL[env].toLowerCase()} settings</Button>}
      </Stack>
    </form>
  );
}
