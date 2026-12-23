/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Bookings } from './Bookings.tsx';
import { Collections } from './Collections.tsx';
import { Handover } from './Handover.tsx';
import { Inventory } from './Inventory.tsx';
import { Loans } from './Loans.tsx';
import { Matching } from './Matching.tsx';
import { Quotes } from './Quotes.tsx';
import { Settings } from './Settings.tsx';
import { Stock } from './Stock.tsx';

export const custom: CustomSections = {
  inventory: Inventory, matching: Matching, quotes: Quotes, bookings: Bookings, collections: Collections, loans: Loans, handover: Handover, stock: Stock, settings: Settings,
};
