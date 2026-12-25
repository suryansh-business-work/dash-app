import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { linkOf, ReviewPage } from './ReviewPage.tsx';

// `/r/<organization>/<code>`, a review link, opens without sign-in.
const at = linkOf(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>{at ? <ReviewPage at={at} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}</StrictMode>,
);
