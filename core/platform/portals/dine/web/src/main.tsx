import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { GuestPage, tableOf } from './Guest.tsx';

// `/t/<organization>/<code>`, the QR code of a table, opens without sign-in.
const at = tableOf(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>{at ? <GuestPage at={at} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}</StrictMode>,
);
