import { Stack, Typography } from '@mui/material';
import { EMPTY_CUSTOMIZATION } from '../../../server/portals/types.ts';
import type { PortalDef } from '../../../server/portals/types.ts';
import { portalApi, type PortalState } from './api.ts';
import { DatabaseCard } from './DatabaseCard.tsx';
import { ModuleFieldsCard } from './ModuleFieldsCard.tsx';

type Props = Readonly<{ projectId: string; portal: PortalDef; state: PortalState; onSaved: (state: PortalState) => void }>;

/** Per-app portal settings: where its database lives and the fields of each customizable module. */
export function SettingsSection({ projectId, portal, state, onSaved }: Props) {
  const path = portalApi(projectId, portal.id);
  const customizable = state.modules.filter((module) => module.customizable);
  return (
    <Stack spacing={2.5}>
      <Typography variant="body2" color="text.secondary">
        These settings apply to {state.project.displayName} only. Other apps keep their own {portal.name} fields and database.
      </Typography>
      <DatabaseCard info={state.database} title={`${portal.name} database`} editPath={`${path}/database`} onSaved={onSaved} />
      {customizable.map((module) => {
        const builtIn = portal.modules.find((item) => item.id === module.id) ?? module;
        const saved = state.customizations[module.id] ?? EMPTY_CUSTOMIZATION;
        // Remount after a save so the draft starts from the saved customization.
        return <ModuleFieldsCard key={`${module.id}-${JSON.stringify(saved)}`} module={module} builtIn={builtIn} saved={saved} path={path} onSaved={onSaved} />;
      })}
      {customizable.length === 0 && <Typography variant="body2" color="text.secondary">{portal.name} has no customizable modules.</Typography>}
    </Stack>
  );
}
