/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Jobs } from './Jobs.tsx';
import { LiveMap } from './LiveMap.tsx';
import { MyRides } from './MyRides.tsx';
import { SettingsPage } from './Settings.tsx';
import { Settlements } from './Settlements.tsx';

export const custom: CustomSections = { jobs: Jobs, map: LiveMap, ride: MyRides, settlements: Settlements, settings: SettingsPage };
