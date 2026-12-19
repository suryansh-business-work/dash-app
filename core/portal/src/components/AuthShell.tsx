import DarkMode from '@mui/icons-material/DarkModeOutlined';
import LightMode from '@mui/icons-material/LightModeOutlined';
import { Alert, Button, IconButton, Stack, Typography } from '@mui/material';
import { useEffect, type ReactNode } from 'react';
import { supportLabel, type PublicLoginPage } from '../../server/platform/loginPageRules.ts';
import { useAuth } from '../auth.tsx';
import { useThemeMode } from '../themeMode.tsx';
import { AuthLink, TAP } from './login/fields.tsx';
import { LoginFrame } from './login/LoginFrame.tsx';
import { useStandardLook } from './login/useStandardLook.ts';

const LOCAL = ['localhost', '127.0.0.1'].includes(window.location.hostname);

type Props = Readonly<{ title: string; subtitle?: string | undefined; page?: PublicLoginPage | null | undefined; notice?: ReactNode; children: ReactNode }>;

/** The sign-in, sign-up and "not a member" pages: the frame with the organization's look, or the standard one. */
export function AuthShell({ title, subtitle, page = null, notice, children }: Props) {
  const { state, refresh } = useAuth();
  const { mode, toggle } = useThemeMode();
  const standard = useStandardLook(!page);
  const dbDown = state.status === 'signedOut' && state.db !== null && !state.db.connected;
  const dark = mode === 'dark';
  const tab = `${title} · ${page?.name ?? 'dashapp.cloud'}`;

  useEffect(() => {
    const before = document.title;
    document.title = tab;
    return () => {
      document.title = before;
    };
  }, [tab]);

  return (
    <LoginFrame
      look={page} standard={standard} title={title} subtitle={subtitle}
      corner={<IconButton onClick={toggle} aria-label={dark ? 'Switch to light theme' : 'Switch to dark theme'} sx={{ width: TAP, height: TAP }}>{dark ? <LightMode fontSize="small" /> : <DarkMode fontSize="small" />}</IconButton>}
      footer={state.status === 'signedIn' ? undefined : <SignInFooter page={page} />}
    >
      <Stack spacing={3}>
        {notice}
        {dbDown && (
          <Alert severity="warning" action={<Button onClick={() => void refresh()} sx={{ minHeight: TAP }}>Try again</Button>}>
            {LOCAL
              ? <>The database is not connected. Run <code>npm run db:start</code> in <code>core/portal</code>.</>
              : 'Sign-in is not available right now. Try again in a few minutes.'}
          </Alert>
        )}
        {children}
      </Stack>
    </LoginFrame>
  );
}

/** The heading and text over the sign-in form: the organization's, or the standard ones. */
export const signInWords = (page: Pick<PublicLoginPage, 'name' | 'heading' | 'text'> | null | undefined): { title: string; subtitle: string | undefined } =>
  page
    ? { title: page.heading || `Sign in to ${page.name}`, subtitle: page.text || undefined }
    : { title: 'Sign in', subtitle: 'Welcome back. Sign in to open your organizations and their portals.' };

/** Under the form: who to ask, and the organization's own Terms and Privacy pages when it has them. */
export function SignInFooter({ page }: Readonly<{ page: PublicLoginPage | null }>) {
  const links = [['Terms', page?.termsUrl], ['Privacy', page?.privacyUrl]].filter((link): link is [string, string] => Boolean(link[1]));
  return (
    <>
      <SignInHelp support={page?.support ?? ''} organization={page?.name ?? null} />
      {links.length > 0 && (
        <Stack component="nav" aria-label="Legal" direction="row" spacing={3}>
          {links.map(([label, href]) => <AuthLink key={label} href={href}>{label}</AuthLink>)}
        </Stack>
      )}
    </>
  );
}

/** Who to ask: the organization's own contact, or the person who invited them. */
function SignInHelp({ support, organization }: Readonly<{ support: string; organization: string | null }>) {
  if (support) {
    return (
      <Typography component="p" sx={{ fontSize: 15, color: 'text.secondary' }}>
        Need help? <AuthLink href={support}>{supportLabel(support)}</AuthLink>
      </Typography>
    );
  }
  return (
    <Typography component="p" sx={{ fontSize: 15, py: 1.25, color: 'text.secondary' }}>
      Need help? Ask {organization ? `an administrator of ${organization}` : 'the administrator who invited you'}.
    </Typography>
  );
}
