import { ColorModeProvider, PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { Consent } from './Consent.tsx';
import { custom } from './custom.tsx';
import { Guide } from './Guide.tsx';
import { ShareOffer } from './Share.tsx';

// `/authorize` is where an AI app sends a person to allow it, `/guide` is the public page on how to connect one
// (no sign-in), `/share/<code>` is the page of somebody a connector was shared with (no sign-in); everything else is the portal.
const PAGES: Record<string, ReactNode> = {
  '/authorize': <ColorModeProvider><Consent query={window.location.search} go={(url) => window.location.assign(url)} /></ColorModeProvider>,
  '/guide': <ColorModeProvider><Guide origin={window.location.origin} /></ColorModeProvider>,
};

const path = window.location.pathname.replace(/\/+$/, '');
const shared = /^\/share\/([^/]+)$/.exec(path)?.[1];
if (shared) PAGES[path] = <ColorModeProvider><ShareOffer code={decodeURIComponent(shared)} /></ColorModeProvider>;

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {PAGES[path] ?? <PortalApp definition={portal as PortalDefinition} custom={custom} />}
  </StrictMode>,
);
