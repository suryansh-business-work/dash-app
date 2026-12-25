/** A small note on the shop page: the cart still waits. Once for a cart nobody touched, and never where it is paid. */
import { t } from '@dashapp/platform-ui';
import Close from '@mui/icons-material/Close';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Snackbar from '@mui/material/Snackbar';
import { useEffect, useState } from 'react';
import { Link as RouterLink, useLocation } from 'react-router-dom';
import { useStore } from './api.ts';

export function Nudge() {
  const { facts: { nudge }, cart, pieces } = useStore();
  const paying = ['/cart', '/checkout'].includes(useLocation().pathname);
  const [due, setDue] = useState(false);
  const waits = !!nudge && cart.length > 0 && !paying;
  useEffect(() => {
    setDue(false);
    if (!waits) return undefined;
    const timer = setTimeout(() => setDue(true), nudge!.minutes * 60_000);
    return () => clearTimeout(timer);
  }, [waits, cart, nudge]);
  const close = () => setDue(false);
  return (
    <Snackbar open={due} autoHideDuration={(nudge?.seconds ?? 0) * 1000} onClose={(_, reason) => { if (reason !== 'clickaway') close(); }} anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}
      message={pieces === 1 ? t('One product waits in your cart.') : t('{{pieces}} products wait in your cart.', { pieces })}
      action={<>
        <Button component={RouterLink} to="/cart" color="inherit" size="small">{t('Open the cart')}</Button>
        <IconButton color="inherit" aria-label={t('Close the note')} onClick={close}><Close fontSize="small" /></IconButton>
      </>} />
  );
}
