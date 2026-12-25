import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { supplierOrgOf, SupplierApp } from './supplier/SupplierApp.tsx';

// Suppliers open an organization's page without a DashApp account; everything else is the portal.
const org = supplierOrgOf(window.location.pathname);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {org ? <SupplierApp org={org} /> : <PortalApp definition={portal as PortalDefinition} custom={custom} />}
  </StrictMode>,
);
