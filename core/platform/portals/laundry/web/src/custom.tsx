/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Counter } from './counter/Counter.tsx';
import { Dispatch } from './dispatch/Dispatch.tsx';
import { Transfers } from './dispatch/Transfers.tsx';
import { SettingsPage } from './office/Settings.tsx';
import { Subscriptions } from './office/Subscriptions.tsx';
import { Wages } from './office/Wages.tsx';
import { OrdersPage } from './orders/OrdersPage.tsx';
import { Batches } from './plant/Batches.tsx';
import { Machines } from './plant/Machines.tsx';
import { Production } from './plant/Production.tsx';
import { Quality } from './plant/Quality.tsx';
import { ScanStation } from './plant/ScanStation.tsx';
import { Stock } from './plant/Stock.tsx';

export const custom: CustomSections = {
  counter: Counter, orders: OrdersPage, production: Production, scan: ScanStation, batches: Batches, quality: Quality, machines: Machines, stock: Stock,
  dispatch: Dispatch, transfers: Transfers, subscriptions: Subscriptions, wages: Wages, settings: SettingsPage,
};
