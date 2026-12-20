import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { ContestApp, contestOrg } from './contests/public/ContestApp.tsx';
import { custom } from './custom.tsx';

// `/c/<org>` is the public page of contests and leaderboards (no sign-in); everything else is the portal.
const org = contestOrg(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {org ? <ContestApp org={org} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}
  </StrictMode>,
);
