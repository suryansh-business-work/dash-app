import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { waitlistOrg } from './waitlist/api.ts';
import { WaitlistPage } from './waitlist/WaitlistPage.tsx';

// Anybody may wait for a place to open at `/waitlist/<organization>`; everything else is the portal.
const org = waitlistOrg(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {org ? <WaitlistPage org={org} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}
  </StrictMode>,
);
