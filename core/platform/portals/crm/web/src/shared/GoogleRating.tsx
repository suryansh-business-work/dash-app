/** "Google rating": looks the company up on Google and keeps its rating, reviews and profile link. */
import { errorMessage, notifyError, notifySuccess, request, usePortal } from '@dashapp/platform-ui';
import StarBorderOutlined from '@mui/icons-material/StarBorderOutlined';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { crmPath } from '../api.ts';

type Found = { rating: number | null; reviews: number | null };

export function GoogleRatingButton({ id, onKept }: Readonly<{ id: string; onKept: () => void }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const look = async () => {
    setBusy(true);
    try {
      const f = await request<Found>(`${crmPath(org.slug)}/companies/${encodeURIComponent(id)}/google-rating`, { method: 'POST' });
      notifySuccess(f.rating === null ? 'Found on Google, without a rating yet.' : `${f.rating} out of 5 on Google, from ${f.reviews ?? 0} reviews.`);
      onKept();
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return <Button color="inherit" variant="outlined" startIcon={<StarBorderOutlined />} disabled={busy} onClick={() => void look()}>Google rating</Button>;
}
