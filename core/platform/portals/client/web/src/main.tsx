import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { BrowserRouter } from 'react-router-dom';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { Apply } from './partners/Apply.tsx';
import { Area } from './partners/Area.tsx';
import { pageOf } from './partners/page.ts';

// `/apply/<organization>` is open to anyone and `/partner` is for people outside; everything else is the portal.
const page = pageOf(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {page === null && <PortalApp definition={portal as PortalDefinition} custom={custom} />}
    {page === 'partner' && <BrowserRouter><Area /></BrowserRouter>}
    {page && typeof page === 'object' && <Apply org={page.apply} />}
  </StrictMode>,
);
