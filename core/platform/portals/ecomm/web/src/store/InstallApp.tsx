/** Keeps the shop as an app, where the browser offers it. */
import { t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useEffect, useState } from 'react';

/** What Chromium browsers send once a page can be installed. */
type Offer = Event & { prompt: () => Promise<{ outcome: string }> };

export function InstallApp() {
  const [offer, setOffer] = useState<Offer | null>(null);
  useEffect(() => {
    const keep = (event: Event) => {
      event.preventDefault();
      setOffer(event as Offer);
    };
    const gone = () => setOffer(null);
    window.addEventListener('beforeinstallprompt', keep);
    window.addEventListener('appinstalled', gone);
    return () => {
      window.removeEventListener('beforeinstallprompt', keep);
      window.removeEventListener('appinstalled', gone);
    };
  }, []);
  if (!offer) return null;
  // An offer can be shown once; the browser sends another when it may be asked again.
  return <Button variant="outlined" color="inherit" sx={{ alignSelf: 'flex-start', minHeight: 44 }} onClick={() => { setOffer(null); void offer.prompt(); }}>{t('Keep the shop as an app')}</Button>;
}
