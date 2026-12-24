/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Appointments } from './Appointments.tsx';
import { Clients } from './Clients.tsx';
import { Commissions } from './Commissions.tsx';
import { Diary } from './Diary.tsx';
import { Plans } from './Plans.tsx';
import { SettingsPage } from './Settings.tsx';

export const custom: CustomSections = { diary: Diary, appointments: Appointments, clients: Clients, plans: Plans, commissions: Commissions, settings: SettingsPage };
