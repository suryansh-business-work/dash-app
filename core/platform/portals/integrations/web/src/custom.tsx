import type { CustomSections } from '@dashapp/platform-ui';
import { AccessPage } from './AccessPage.tsx';
import { CallingPage } from './CallingPage.tsx';
import { Connections } from './Connections.tsx';
import { DnsPage } from './DnsPage.tsx';
import { Guide } from './Guide.tsx';
import { ModelsPage } from './ModelsPage.tsx';
import { PortalsPage } from './PortalsPage.tsx';
import { ShipmentsPage } from './ShipmentsPage.tsx';

/** Pages for the `custom` sections in portal.json. */
export const custom: CustomSections = { access: AccessPage, 'ai-models': ModelsPage, calling: CallingPage, connections: Connections, dns: DnsPage, guide: Guide, portals: PortalsPage, shipments: ShipmentsPage };
