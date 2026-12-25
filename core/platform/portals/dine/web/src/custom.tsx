/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Floor } from './Floor.tsx';
import { Kitchen } from './Kitchen.tsx';
import { Market } from './Market.tsx';
import { Menu } from './Menu.tsx';
import { Orders } from './Orders.tsx';
import { Reservations } from './Reservations.tsx';
import { SettingsPage } from './Settings.tsx';

export const custom: CustomSections = { orders: Orders, floor: Floor, kitchen: Kitchen, reservations: Reservations, menu: Menu, market: Market, settings: SettingsPage };
