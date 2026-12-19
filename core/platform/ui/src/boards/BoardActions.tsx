import Share from '@mui/icons-material/IosShare';
import Tv from '@mui/icons-material/Tv';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { canManage, usePortal } from '../context.ts';
import { t } from '../i18n/texts.ts';
import { tvPath } from './api.ts';
import { ShareBoard } from './ShareBoard.tsx';

/** "TV view" of a dashboard, and for owners and admins "Share" with its links. */
export function BoardActions({ id, name }: Readonly<{ id: string; name: string }>) {
  const { org, session } = usePortal();
  const [sharing, setSharing] = useState(false);
  return (
    <>
      <Button color="inherit" variant="outlined" startIcon={<Tv />} component={Link} to={tvPath(org.slug, id)}>{t('TV view')}</Button>
      {canManage(session, org) && <Button color="inherit" variant="outlined" startIcon={<Share />} onClick={() => setSharing(true)}>{t('Share')}</Button>}
      {sharing && <ShareBoard id={id} name={name} onClose={() => setSharing(false)} />}
    </>
  );
}
