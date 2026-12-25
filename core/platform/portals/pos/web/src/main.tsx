import { PortalApp, type PortalDefinition } from '@dashapp/platform-ui';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import portal from '../../portal.json';
import { custom } from './custom.tsx';
import { GuestPage, publicToken } from './GuestPage.tsx';
import { isKitchen, KitchenDevice } from './KitchenDevice.tsx';
import { isPaid, Paid } from './Paid.tsx';

// `/s/<token>` (a table's QR page or an offer to answer) `/kitchen` (a paired kitchen screen) and
// `/paid` (after paying the counter's QR) open without sign-in.
const token = publicToken(window.location.pathname);

function Root() {
  if (token) return <GuestPage token={token} />;
  if (isKitchen(window.location.pathname)) return <KitchenDevice />;
  if (isPaid(window.location.pathname)) return <Paid />;
  return <PortalApp definition={portal as PortalDefinition} custom={custom} />;
}

createRoot(document.getElementById('root')!).render(<StrictMode><Root /></StrictMode>);
