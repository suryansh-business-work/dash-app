/** The booking page of an organization at `/p/<org>`, in its own colours and open to everybody once it is turned on in the settings. */
import { ApiError, ColorModeProvider, ConfirmProvider, Loading, Problem, ThemeToggle, ToastHost, useApi } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import { getContrastRatio } from '@mui/material/styles';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { BrowserRouter, Route, Link as RouterLink, Routes, useLocation } from 'react-router-dom';
import { StopPage } from './Follow.tsx';
import { HomePage } from './HomePage.tsx';
import { InvitePage } from './InvitePage.tsx';
import { EventPage, ServicePage } from './ItemPages.tsx';
import { MyBooking } from './MyBooking.tsx';
import { useVisit, VisitContext, type Facts, type Shown, type Worn } from './page.ts';
import { Note } from './parts.tsx';

/** Black or white, whichever is easier to read on `colour`. */
export const textOn = (colour: string): string => (getContrastRatio(colour, '#ffffff') >= getContrastRatio(colour, '#000000') ? '#ffffff' : '#000000');

/** The colours of the page that is open: those of its event, or else of the organization. */
function useLook(): { colour: string; look: Facts['look'] } {
  const { facts, worn } = useVisit();
  const { pathname } = useLocation();
  const own = worn?.path === pathname ? worn : null;
  return { colour: own?.colour || facts.colour, look: (own?.look || facts.look) as Facts['look'] };
}

function Frame() {
  const { api, facts } = useVisit();
  const { pathname } = useLocation();
  const { colour, look } = useLook();
  // Newer browsers answer a promise, which is no way to end an effect.
  useEffect(() => { void window.scrollTo(0, 0); }, [pathname]);
  const corner = facts.shape === 'round' ? '12px' : '2px';
  const contacts = [
    facts.email && <Link key="email" href={`mailto:${facts.email}`}>{facts.email}</Link>, facts.phone && <Link key="phone" href={`tel:${facts.phone}`}>{facts.phone}</Link>,
    facts.website && <Link key="website" href={facts.website} target="_blank" rel="noopener noreferrer">Website</Link>, facts.privacyUrl && <Link key="privacy" href={facts.privacyUrl} target="_blank" rel="noopener noreferrer">Privacy</Link>,
  ].filter(Boolean);
  return (
    <Box
      sx={{
        '--corner': corner, minHeight: '100vh', display: 'flex', flexDirection: 'column', bgcolor: 'background.default', color: 'text.primary', borderTop: `6px solid ${colour}`,
        '& .MuiButton-root, & .MuiOutlinedInput-root, & .MuiAlert-root': { borderRadius: corner },
        '& .MuiButton-contained:not(.Mui-disabled)': { bgcolor: colour, color: textOn(colour), border: 1, borderColor: 'divider', '&:hover': { bgcolor: colour, textDecoration: 'underline' } },
        '& .MuiButton-root': { minHeight: 44 },
      }}
    >
      <Box component="header" sx={{ display: 'flex', alignItems: 'center', gap: 1.5, width: '100%', maxWidth: 960, mx: 'auto', px: 2, py: 1.5 }}>
        <Link component={RouterLink} to="/" color="inherit" underline="hover" sx={{ display: 'flex', alignItems: 'center', gap: 1.5, minHeight: 44, flexGrow: 1, minWidth: 0 }}>
          {facts.logo && <img src={`${api}/logo`} alt="" style={{ maxHeight: 40, maxWidth: 120 }} />}
          <Typography component="span" sx={{ fontWeight: 700, overflowWrap: 'anywhere' }}>{facts.name}</Typography>
        </Link>
        {look === 'auto' && <ThemeToggle />}
      </Box>
      <Box component="main" sx={{ flexGrow: 1, width: '100%', maxWidth: 960, mx: 'auto', px: 2, py: 2, display: 'flex', flexDirection: 'column', gap: 2.5 }}>
        <Routes>
          <Route path="/" element={<HomePage />} />
          <Route path="/s/:id" element={<ServicePage />} />
          <Route path="/e/:id" element={<EventPage />} />
          <Route path="/my" element={<MyBooking />} />
          <Route path="/invite" element={<InvitePage />} />
          <Route path="/stop" element={<StopPage />} />
          <Route path="*" element={<Note text="There is nothing at this address." />} />
        </Routes>
      </Box>
      <Box component="footer" sx={{ width: '100%', maxWidth: 960, mx: 'auto', px: 2, py: 3, display: 'flex', flexWrap: 'wrap', gap: 2 }}>{contacts}</Box>
    </Box>
  );
}

/** Light or dark is chosen once when the frame is made, so another choice makes a new one. */
function Dressed() {
  const { look } = useLook();
  return (
    <ColorModeProvider key={look} initial={look === 'auto' ? undefined : look}>
      <ConfirmProvider><Frame /></ConfirmProvider>
      <ToastHost />
    </ColorModeProvider>
  );
}

function Open({ org, api, facts }: Readonly<{ org: string; api: string; facts: Facts }>) {
  const [shown, show] = useState<Shown | null>(null);
  const [worn, wear] = useState<Worn | null>(null);
  return <VisitContext.Provider value={{ org, api, facts, shown, show, worn, wear }}><BrowserRouter basename={`/p/${org}`}><Dressed /></BrowserRouter></VisitContext.Provider>;
}

export function BookingApp({ org }: Readonly<{ org: string }>) {
  const api = `/api/public/bookings/${org}`;
  const { data, error, reload } = useApi<Facts>(api);
  if (data) return <Open org={org} api={api} facts={data} />;
  const closed = error instanceof ApiError && error.status === 404;
  return (
    <ColorModeProvider>
      <Box component="main" sx={{ p: 3 }}>
        {!error && <Loading />}
        {closed && <Note text="This booking page is not open." />}
        {error && !closed && <Problem error={error} retry={reload} />}
      </Box>
    </ColorModeProvider>
  );
}
