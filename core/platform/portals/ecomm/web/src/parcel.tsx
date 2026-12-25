/** What staff and shoppers see of a parcel alike: the names of its status, its times and the places it was seen at. */
import { formatDateTime, msg, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';

export type ParcelStep = { at: string; text: string; place: string };

export const PARCEL_LABELS: Record<string, string> = {
  asked: msg('Being booked'), failed: msg('Not booked'), booked: msg('Booked'), 'picked-up': msg('Fetched by the courier'), 'in-transit': msg('On its way'), 'out-for-delivery': msg('Out for delivery'),
  'failed-delivery': msg('Could not be delivered'), delivered: msg('Delivered'), returning: msg('Coming back'), returned: msg('Came back'), lost: msg('Lost'), cancelled: msg('Cancelled'),
};

/** The same of the goods of a return, which a courier fetches from the customer: they go the other way. */
export const BACK_LABELS: Record<string, string> = {
  ...PARCEL_LABELS, 'picked-up': msg('Fetched from the customer'), 'out-for-delivery': msg('Arrives today'), 'failed-delivery': msg('The shop could not be reached'), delivered: msg('Back at the shop'),
  returning: msg('Going back to the customer'), returned: msg('Back at the customer'),
};

/** A courier's time as people read it; a text that is no time stays as it is. */
export const courierTime = (at: string): string => (Number.isNaN(Date.parse(at)) ? at : formatDateTime(at));

/** Where the courier saw the parcel, newest first as the courier sends it. */
export function ParcelSteps({ steps }: Readonly<{ steps: readonly ParcelStep[] }>) {
  return (
    <Box component="ol" aria-label={t('Where the parcel was')} sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 0.75 }}>
      {steps.map((s, i) => (
        <Typography key={`${s.at}-${i}`} component="li" variant="body2" sx={{ overflowWrap: 'anywhere' }}>
          {[s.at && courierTime(s.at), s.text, s.place].filter(Boolean).join(' · ')}
        </Typography>
      ))}
    </Box>
  );
}
