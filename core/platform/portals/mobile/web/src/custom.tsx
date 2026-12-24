/** The portal's own page; every other section is drawn from `portal.json`. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Studio } from './Studio.tsx';

export const custom: CustomSections = { studio: Studio };
