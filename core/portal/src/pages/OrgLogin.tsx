import { Alert, Button, LinearProgress, Stack, Typography } from '@mui/material';
import { useCallback, useEffect, useState } from 'react';
import { useParams, useSearchParams } from 'react-router-dom';
import type { LoginAccess } from '../../server/platform/loginPages.ts';
import { supportLabel, type PublicLoginPage } from '../../server/platform/loginPageRules.ts';
import { api, ApiError } from '../api.ts';
import { useAuth } from '../auth.tsx';
import { AfterSignIn } from '../components/AfterSignIn.tsx';
import { AuthShell } from '../components/AuthShell.tsx';
import { AuthLink, SubmitButton, TAP } from '../components/login/fields.tsx';
import { ForgotPasswordPage } from './ForgotPassword.tsx';
import { ResetPasswordPage } from './ResetPassword.tsx';
import { SignInPage } from './SignIn.tsx';
import { SignUpPage } from './SignUp.tsx';

type Loaded<T> = { status: 'loading' } | { status: 'ready'; data: T } | { status: 'none' } | { status: 'failed' };

/** Loads something that may not exist: 404 is an answer (`none`), anything else that goes wrong can be tried again. */
function useMaybe<T>(path: string | null): { result: Loaded<T>; retry: () => void } {
  const [result, setResult] = useState<Loaded<T>>({ status: 'loading' });
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let current = true;
    setResult({ status: path === null ? 'none' : 'loading' });
    if (path !== null) {
      api<T>(path).then(
        (data) => current && setResult({ status: 'ready', data }),
        (error: unknown) => current && setResult({ status: error instanceof ApiError && error.status === 404 ? 'none' : 'failed' }),
      );
    }
    return () => {
      current = false;
    };
  }, [path, attempt]);
  return { result, retry: useCallback(() => setAttempt((n) => n + 1), []) };
}

/** `/login/Acme ` works like `/login/acme`. Anything that cannot be a link is not asked for. */
function useLink(): { slug: string; path: string | null } {
  const slug = (useParams().slug ?? '').trim().toLowerCase();
  return { slug, path: /^[a-z0-9-]{3,40}$/.test(slug) ? `/login-pages/${slug}` : null };
}

const VIEWS = { signin: SignInPage, signup: SignUpPage, forgot: ForgotPasswordPage, reset: ResetPasswordPage };

/**
 * /login/<link> and the pages around it (signup, forgot, reset), signed out: the same forms with the organization's
 * look. An unknown or switched-off link shows the standard pages and says nothing about it.
 */
export function OrgLoginPage({ view = 'signin' }: Readonly<{ view?: keyof typeof VIEWS }>) {
  const { slug, path } = useLink();
  // The portal they came from, when the organization gave it a look of its own.
  const portal = useSearchParams()[0].get('portal');
  const { result, retry } = useMaybe<PublicLoginPage>(path && portal ? `${path}?portal=${encodeURIComponent(portal)}` : path);
  if (result.status === 'loading') return <LinearProgress aria-label="Loading" />;
  const Asked = VIEWS[view];
  if (result.status === 'none') return <Asked />;
  const page = result.status === 'ready' ? result.data : null;
  const notice = result.status === 'failed' && (
    <Alert severity="info" action={<Button onClick={retry} sx={{ minHeight: TAP }}>Try again</Button>}>Could not load this page’s look. You can still sign in.</Alert>
  );
  const Page = view === 'signup' && page?.showSignUp === false ? SignInPage : Asked;
  return <Page base={`/login/${slug}`} page={page} notice={notice} />;
}

/**
 * /login/<link>, signed in (just now or already): members go to the organization, or to `?next=`, and its partners
 * to the way to their partner page. Anyone else is told that this account is not part of it; nothing is changed for them.
 */
export function OrgEntryPage() {
  const { slug, path } = useLink();
  const { state, signOut } = useAuth();
  const { result, retry } = useMaybe<LoginAccess>(path && `${path}/access`);
  const outside = result.status === 'ready' && !result.data.member && !result.data.partner ? result.data : null;
  const look = useMaybe<PublicLoginPage>(outside ? `/login-pages/${slug}` : null).result;

  if (result.status === 'loading' || (outside && look.status === 'loading')) return <LinearProgress aria-label="Loading" />;
  if (result.status === 'none') return <AfterSignIn />;
  if (result.status === 'failed') {
    return (
      <AuthShell title="You are signed in" subtitle="The organization could not be loaded.">
        <Alert severity="error">Could not reach the server. Check your connection and try again.</Alert>
        <Button variant="contained" onClick={retry} sx={{ minHeight: TAP }}>Try again</Button>
      </AuthShell>
    );
  }
  if (result.data.member) return <AfterSignIn home={`/my-organizations/${result.data.org}`} />;
  if (result.data.partner) return <AfterSignIn home="/my-organizations" />;
  const page = look.status === 'ready' ? look.data : null;
  const { name } = result.data;
  return (
    <AuthShell page={page} title={`You are not a member of ${name}`}>
      <Stack spacing={3}>
        <Alert severity="warning">
          {state.status === 'signedIn' && <>You are signed in as <strong>{state.user.email}</strong>, but this account does not belong to {name}. </>}
          Ask an administrator of {name} to invite this email address, or use another account.
          {page?.support && <> Contact: <AuthLink href={page.support}>{supportLabel(page.support)}</AuthLink></>}
        </Alert>
        <form onSubmit={(event) => { event.preventDefault(); void signOut(); }}>
          <SubmitButton color={page?.brandColor}>Use another account</SubmitButton>
        </form>
        <Typography component="div" sx={{ textAlign: 'center' }}><AuthLink to="/my-organizations">Go to my organizations</AuthLink></Typography>
      </Stack>
    </AuthShell>
  );
}
