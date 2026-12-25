/** Where a customer lands after paying the QR of the counter (`/paid`): a thank you, without sign-in. */
import { ColorModeProvider } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';

/** Whether a path opens the thank-you page. */
export const isPaid = (pathname: string): boolean => /^\/paid\/?$/.test(pathname);

export function Paid() {
  return (
    <ColorModeProvider>
      <Box component="main" sx={{ minHeight: '100vh', display: 'grid', placeContent: 'center', textAlign: 'center', p: 3, bgcolor: 'background.default' }}>
        <Typography variant="h4" component="h1">Thank you!</Typography>
        <Typography color="text.secondary">Your payment is on its way to the counter. You can close this page.</Typography>
      </Box>
    </ColorModeProvider>
  );
}
