/** The portal's own pages; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { GetApp } from './GetApp.tsx';
import { Studio } from './Studio.tsx';

export const custom: CustomSections = { studio: Studio, get: GetApp };
