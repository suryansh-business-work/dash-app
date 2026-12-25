/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Counts } from './Counts.tsx';
import { Orders } from './Orders.tsx';
import { SettingsPage } from './Settings.tsx';
import { Stock } from './Stock.tsx';
import { Contacts } from './SupplierContacts.tsx';
import { Invoices } from './SupplierInvoices.tsx';

export const custom: CustomSections = { stock: Stock, counts: Counts, 'purchase-orders': Orders, 'supplier-invoices': Invoices, 'supplier-contacts': Contacts, settings: SettingsPage };
