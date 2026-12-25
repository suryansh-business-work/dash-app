import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { bugToken, PublicBug } from './PublicBug.tsx';

// `/s/<token>` is a bug somebody shared (no sign-in); everything else is the portal.
const token = bugToken(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {token ? <PublicBug token={token} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}
  </StrictMode>,
);
