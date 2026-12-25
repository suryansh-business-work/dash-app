import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { TrackPage, trackOf } from './TrackPage.tsx';

// `/t/<organization>/<code>`, the link a customer gets, opens without sign-in.
const at = trackOf(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>{at ? <TrackPage at={at} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}</StrictMode>,
);
