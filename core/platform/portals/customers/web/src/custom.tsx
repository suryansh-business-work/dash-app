/** The portal's own pages by section; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Customers } from './Customers.tsx';
import { Feedback } from './Feedback.tsx';
import { Segments } from './Segments.tsx';
import { SettingsPage } from './Settings.tsx';
import { Vouchers } from './Vouchers.tsx';

export const custom: CustomSections = { customers: Customers, segments: Segments, vouchers: Vouchers, feedback: Feedback, settings: SettingsPage };
