/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Counter } from './Counter.tsx';
import { Devices } from './Devices.tsx';
import { Offers } from './Offers.tsx';
import { Poster } from './Poster.tsx';
import { ReportPage } from './Report.tsx';
import { Sales } from './Sales.tsx';
import { Settings } from './Settings.tsx';
import { Shifts } from './Shifts.tsx';
import { Staff } from './Staff.tsx';

export const custom: CustomSections = { counter: Counter, devices: Devices, offers: Offers, poster: Poster, report: ReportPage, sales: Sales, shifts: Shifts, staff: Staff, settings: Settings };
