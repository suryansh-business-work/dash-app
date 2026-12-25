/** A place on the map as a message: found by its name, or where the person is now. It is sent once and does not follow them. */
import { FormDialog, FormText, notifyError, t, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Typography from '@mui/material/Typography';
import type { PlaceDetails } from '../api.ts';
import { mapLink, PlaceSearch } from '../OwnSettings.tsx';
import { type Message, type Place, post, type Thread, threadApi } from './api.ts';

const MOST_LABEL = 200;
const schema = y.object({
  label: y.string().trim().default('').max(MOST_LABEL, `Keep the name to ${MOST_LABEL} characters`),
  at: y.mixed<{ lat: number; lng: number }>().nullable().default(null),
});
const digits = (n: number) => Number(n.toFixed(6));
const numbers = ({ lat, lng }: { lat: number; lng: number }) => `${lat}, ${lng}`;

export function PlaceCard({ place }: Readonly<{ place: Place }>) {
  return (
    <Box sx={{ my: 0.5, p: 1, maxWidth: 420, borderLeft: 3, borderColor: 'primary.main', bgcolor: 'action.hover', borderRadius: 1 }}>
      <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{place.label || t('A place on the map')}</Typography>
      <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }}>{numbers(place)}</Typography>
      <Link href={mapLink(place.lat, place.lng)} target="_blank" rel="noopener noreferrer" variant="body2">{t('Open the map')}</Link>
    </Box>
  );
}

export function PlaceDialog({ thread, replyTo, onSent, onClose }: Readonly<{ thread: Thread; replyTo: Message | null; onSent: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: { label: '', at: null as { lat: number; lng: number } | null },
    onSubmit: async ({ label, at }) => {
      await post(threadApi(org.slug, thread.id, '/messages'), { text: '', replyTo: replyTo?.id ?? null, place: { ...at, label } });
      onSent();
      onClose();
    },
  });
  const at = form.watch('at');
  const put = (lat: number, lng: number) => form.setValue('at', { lat: digits(lat), lng: digits(lng) }, { shouldDirty: true });
  const picked = (p: PlaceDetails) => {
    put(p.lat, p.lng);
    form.setValue('label', [p.line1, p.line2, p.city].filter(Boolean).join(', ').slice(0, MOST_LABEL), { shouldDirty: true });
  };
  const here = () => {
    if (!navigator.geolocation) return notifyError(t('This browser cannot tell where you are. Search for the place.'));
    navigator.geolocation.getCurrentPosition(
      ({ coords }) => put(coords.latitude, coords.longitude),
      () => notifyError(t('We could not find where you are. Allow the location, or search for the place.')),
    );
  };
  return (
    <FormDialog title={t('Send a place')} description={t('It is sent once, to the people of this conversation. It does not follow you.')} submitLabel={t('Send the place')} disabled={!at} form={form} onClose={onClose}>
      <PlaceSearch onPick={picked} />
      <Box><Button variant="outlined" color="inherit" onClick={here}>{t('Where I am now')}</Button></Box>
      <FormText name="label" label={t('Name of the place')} hint={t('Such as Head office or Gate 3.')} />
      {at && <Typography variant="body2"><Link href={mapLink(at.lat, at.lng)} target="_blank" rel="noopener noreferrer">{t('Check it on the map')}</Link>{` · ${numbers(at)}`}</Typography>}
    </FormDialog>
  );
}
