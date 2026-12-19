import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { PublicPage, pageToken } from './PublicPage.tsx';

// `/s/<token>` is a page people open without sign-in; everything else is the portal.
const token = pageToken(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {token ? <PublicPage token={token} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}
  </StrictMode>,
);
