/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Activity } from './Activity.tsx';
import { Counter } from './Counter.tsx';
import { Devices } from './Devices.tsx';
import { FloorPage } from './Floor.tsx';
import { Kitchen } from './Kitchen.tsx';
import { Live } from './Live.tsx';
import { MenuPage } from './Menu.tsx';
import { Offers } from './Offers.tsx';
import { Orders } from './Orders.tsx';
import { Poster } from './Poster.tsx';
import { RefundRequests } from './RefundRequests.tsx';
import { ReportPage } from './Report.tsx';
import { Requests } from './Requests.tsx';
import { Sales } from './Sales.tsx';
import { Settings } from './Settings.tsx';
import { Shifts } from './Shifts.tsx';
import { Staff } from './Staff.tsx';

export const custom: CustomSections = {
  activity: Activity, counter: Counter, devices: Devices, floor: FloorPage, kitchen: Kitchen, live: Live, menu: MenuPage, offers: Offers, orders: Orders, poster: Poster,
  'refund-requests': RefundRequests, report: ReportPage, requests: Requests, sales: Sales, shifts: Shifts, staff: Staff, settings: Settings,
};
