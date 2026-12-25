import CheckCircle from '@mui/icons-material/CheckCircle';
import OpenInNew from '@mui/icons-material/OpenInNew';
import { Alert, Box, Link, Stack, Tab, Tabs, ToggleButton, ToggleButtonGroup, Typography } from '@mui/material';
import { useState } from 'react';
import { envKeysFor, type EnvKey, type IntegrationDef } from '../../../server/catalog/index.ts';
import type { IntegrationState, Mode } from '../../../server/integrations.ts';
import { api } from '../../api.ts';
import { basePath, ENV_LABEL, type Target } from './api.ts';
import { BrandIcon } from './BrandIcon.tsx';
import { EnvForm } from './EnvForm.tsx';
import { TestPanel } from './TestPanel.tsx';
import { FormDrawer } from '../FormDrawer.tsx';

type Props = Readonly<{ def: IntegrationDef; target: Target; state: IntegrationState; onChange: (state: IntegrationState) => void; onClose: () => void }>;

/** Configure one integration: environments as tabs; in an app, choose between the global settings and app-specific ones. */
export function ConfigureDialog({ def, target, state, onChange, onClose }: Props) {
  const envs = envKeysFor(def);
  const [env, setEnv] = useState<EnvKey>(envs[0] ?? 'shared');
  const [modeError, setModeError] = useState<string | null>(null);
  const [unsaved, setUnsaved] = useState(false);
  const isApp = target.scope === 'app';

  const changeMode = async (mode: Mode) => {
    try {
      onChange(await api<IntegrationState>(`${basePath(target, def.id)}/mode`, { method: 'PUT', body: { mode } }));
      setModeError(null);
    } catch (error) {
      setModeError(error instanceof Error ? error.message : 'Could not change the mode');
    }
  };

  return (
    <FormDrawer title={def.name} width="md" onClose={onClose} changed={unsaved} trackInput={false} cancelLabel="Close">
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', mb: 2, flexWrap: 'wrap' }}>
        <BrandIcon def={def} size={36} />
        <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1, flexBasis: 200 }}>{def.description}</Typography>
        <Link href={def.docsUrl} target="_blank" rel="noopener noreferrer" sx={{ display: 'flex', alignItems: 'center', gap: 0.5, fontSize: 13 }}>Setup guide <OpenInNew sx={{ fontSize: 14 }} /></Link>
      </Stack>
      {isApp && (
        <Box sx={{ mb: 2 }}>
          <ToggleButtonGroup exclusive size="small" value={state.mode} onChange={(_, value: Mode | null) => value && void changeMode(value)} aria-label="Settings source">
            <ToggleButton value="inherit">Use global settings</ToggleButton>
            <ToggleButton value="override">Customize for this app</ToggleButton>
          </ToggleButtonGroup>
          <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mt: 0.5 }}>
            {state.mode === 'inherit' ? 'This app uses the portal-wide settings from Integrations.' : 'Fields you fill here replace the global values for this app; blank fields still inherit.'}
          </Typography>
          {state.mode === 'inherit' && !state.global?.enabled && <Alert severity="warning" sx={{ mt: 1 }}>{def.name} is not enabled globally. Enable and configure it in Integrations, or customize it for this app.</Alert>}
          {modeError && <Alert severity="error" sx={{ mt: 1 }}>{modeError}</Alert>}
        </Box>
      )}
      {envs.length > 1 && (
        <Tabs value={env} onChange={(_, value: EnvKey) => setEnv(value)} sx={{ mb: 2 }} aria-label="Environment">
          {envs.map((key) => (
            <Tab key={key} value={key} label={ENV_LABEL[key]} iconPosition="end"
              icon={state.envs[key]?.configured ? <CheckCircle color="success" sx={{ fontSize: 16 }} aria-label="configured" /> : undefined} />
          ))}
        </Tabs>
      )}
      {(!isApp || state.mode === 'override') && <EnvForm key={`${env}-${state.mode}`} def={def} target={target} state={state} env={env} onChange={onChange} onDirty={setUnsaved} />}
      <TestPanel def={def} target={target} state={state} env={env} onChange={onChange} />
    </FormDrawer>
  );
}
