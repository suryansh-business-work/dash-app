import { SectionHeader } from '@dashapp/platform-ui';
import { Box, Card, Stack, Typography } from '@mui/material';

const FLOWS = [
  {
    portal: 'Communications',
    what: 'Messages (WhatsApp, SMS, email)',
    how: 'Create a message with status Queued. Integrations sends it through the default connection for its channel and sets it to Sent or Failed; once the provider reports, to Delivered or Read. When the provider is busy, it is tried again by itself.',
  },
  {
    portal: 'CRM',
    what: 'Calls',
    how: 'Log a call with status Queued. Your phone rings first, then the customer; the call shows Initiated, then Completed or Failed.',
  },
  {
    portal: 'Marketing',
    what: 'Social posts',
    how: 'Set a post to Queued. It is published to the chosen network and the post link is saved on it.',
  },
  {
    portal: 'Marketing',
    what: 'Comments, chats and followers',
    how: 'Switch on Read figures and comments, Direct messages or Mentions on a social connection and authorize it again. Facebook and Instagram can also post news at once: More → Receive comments and chats.',
  },
  {
    portal: 'Any portal',
    what: 'Incoming email',
    how: 'Switch on Read incoming email on a Gmail or Microsoft 365 connection and authorize it again. Portals then hear of each new mail in its inbox.',
  },
  {
    portal: 'Communications',
    what: 'Email warm-up',
    how: 'Switch on Email warm-up on a Gmail connection and authorize it again: Google asks for one more permission, to change mail. Email senders (SMTP and the sending services) join without it. Communications then sends, finds, moves and answers warm-up mail through them; Revoke Google access in the menu takes the permission back.',
  },
  {
    portal: 'Finance',
    what: 'Payments',
    how: 'A payment gateway posts each payment, refund and settlement, and Finance takes them in. Refunds, payouts and bank account checks go out only when Finance asks for them.',
  },
  {
    portal: 'Any portal',
    what: 'Parcels',
    how: 'A portal with orders asks the courier connection for prices, a booking and a label. Parcels shows where each one is, and the portal hears of every change.',
  },
  {
    portal: 'Marketing',
    what: 'App and browser notifications',
    how: 'A notification for a customer goes to each of their registered devices through App push (Firebase) or Browser push.',
  },
  {
    portal: 'Any portal',
    what: 'Maps',
    how: 'Address fields and map views use the default map connection: Google Maps, Mapbox, MapTiler, HERE, TomTom, or Leaflet with OpenStreetMap.',
  },
];

const STEPS = [
  ['Connect', 'Pick a group on the left, then a provider. Follow its "Before you start" steps and paste the keys; sign-in providers open their consent screen.'],
  ['Test', 'Test checks the keys with the provider; every test is kept in the Test log. Send test, Upload or Try a prompt does one real thing.'],
  ['Choose', 'Each slot (WhatsApp, SMS, storage…) uses one connection: its default, while switched on and working. Tick portals on a connection to keep it for them alone.'],
  ['Receive', 'Give WhatsApp, SMS and email providers the address under More → Receive reports, so portals see what was delivered, read or failed. Payment gateways take theirs under Receive payment news.'],
  ['Watch', 'Every connection is tested daily. Needs attention lists what stopped working, sign-ins that end soon and low credit; Diagnostics shows why.'],
  ['Move', 'Download one connection or all of them as a file, keys sealed by a passphrase, and upload it into another organization.'],
  ['Ask', 'Missing a provider? Request an integration; the platform team answers under Requests.'],
] as const;

/** How the other portals use the connections made here. */
export function Guide({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Keys stay here, encrypted. Other portals ask Integrations to send, upload or ask, and see the result on their own records." />
      <Box sx={{ display: 'grid', gap: 1, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, 1fr)', md: 'repeat(4, 1fr)' } }}>
        {STEPS.map(([name, text], i) => (
          <Card key={name} variant="outlined" sx={{ p: 1.25 }}>
            <Typography variant="caption" color="primary" sx={{ fontWeight: 700 }}>
              {i + 1}
            </Typography>
            <Typography variant="subtitle2">{name}</Typography>
            <Typography variant="body2" color="text.secondary">
              {text}
            </Typography>
          </Card>
        ))}
      </Box>
      <Card variant="outlined">
        {FLOWS.map((f) => (
          <Box key={f.what} sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '180px 1fr' }, gap: { xs: 0.25, sm: 1.5 }, px: 1.5, py: 1, '& + &': { borderTop: 1, borderColor: 'divider' } }}>
            <Box>
              <Typography variant="subtitle2">{f.what}</Typography>
              <Typography variant="caption" color="text.secondary">
                {f.portal}
              </Typography>
            </Box>
            <Typography variant="body2" color="text.secondary">
              {f.how}
            </Typography>
          </Box>
        ))}
      </Card>
      <Typography variant="body2" color="text.secondary">
        Every send, upload and prompt is logged under Deliveries with the provider's reference, or its error in its own words. Storage, app store, code, DNS, analytics and AI
        connections are kept and tested here, ready for the portals that use them.
      </Typography>
    </Stack>
  );
}
