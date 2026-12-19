import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { boardOf, PublicGigs } from './gigs/PublicGigs.tsx';

// `/gigs/<org>` is an organization's public gig board (no sign-in); everything else is the portal.
const board = boardOf(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {board ? <PublicGigs org={board} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}
  </StrictMode>,
);
