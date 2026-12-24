import { Alert, LinearProgress, Stack } from '@mui/material';
import { useState, type ReactNode } from 'react';
import { useForm } from 'react-hook-form';
import { useLocation, useSearchParams } from 'react-router-dom';
import type { SecondStep } from '../../server/account/signIn.ts';
import type { SignInInput } from '../../server/authSchemas.ts';
import type { Ways } from '../../server/account/google.ts';
import type { PublicLoginPage } from '../../server/platform/loginPageRules.ts';
import { api, useApi, type PublicUser } from '../api.ts';
import { safeNext, useAuth } from '../auth.tsx';
import { AuthShell, signInWords } from '../components/AuthShell.tsx';
import { AuthField, AuthLink, FieldLink, FormError, FormNote, PasswordField, SubmitButton } from '../components/login/fields.tsx';
import { GoogleButton, GoogleProblem, useGoogleReturn } from '../components/login/GoogleButton.tsx';
import { SecondStepForm } from '../components/login/SecondStepForm.tsx';
import { submitError } from '../components/login/submitError.ts';
import { signInForm } from '../forms/auth.ts';
import { checkWith } from '../forms/check.ts';

/** `base` and `page` come from an organization's own login page (OrgLogin.tsx); without them it is the standard one. */
export type AuthPageProps = Readonly<{ base?: string; page?: PublicLoginPage | null; notice?: ReactNode }>;

export function SignInPage({ base, page, notice }: AuthPageProps) {
  const { refresh } = useAuth();
  const [params] = useSearchParams();
  // Set by ResetPassword.tsx.
  const passwordChanged = (useLocation().state as { passwordChanged?: boolean } | null)?.passwordChanged === true;
  const next = params.get('next');
  const keepNext = next ? `?next=${encodeURIComponent(next)}` : '';
  const [formError, setFormError] = useState<string | null>(null);
  const [step, setStep] = useState<SecondStep['twoFactor'] | null>(null);
  const { data: ways } = useApi<Ways>('/auth/ways');
  const { register, handleSubmit, setError, formState: { errors, isSubmitting } } = useForm<SignInInput>({
    resolver: checkWith(signInForm),
    defaultValues: { email: '', password: '' },
  });

  const signedIn = async () => {
    const target = safeNext(next);
    // /sso is a server page that sends the person back to the portal they came from. An organization's page first
    // checks that they belong to it.
    if (target?.kind === 'server' && !base) window.location.assign(target.to);
    // Learn the role; the signed-in route then forwards to `next`, the organization or the home page.
    else await refresh();
  };

  const onSubmit = handleSubmit(async (values) => {
    setFormError(null);
    try {
      const reply = await api<PublicUser | SecondStep>('/auth/signin', { method: 'POST', body: values });
      if ('twoFactor' in reply) setStep(reply.twoFactor);
      else await signedIn();
    } catch (error) {
      submitError(error, ['email', 'password'], setError, setFormError);
    }
  });

  const google = useGoogleReturn(async (reply) => {
    if ('twoFactor' in reply) setStep(reply.twoFactor);
    else await signedIn();
  });
  if (google.working) return <AuthShell page={page} title="Signing in…" subtitle="One moment, we are checking what Google said."><LinearProgress aria-label="Signing in" /></AuthShell>;

  if (step) {
    return (
      <AuthShell page={page} title="One more step" subtitle="Your password is right. Now show that it is you.">
        <SecondStepForm step={step} color={page?.brandColor} onDone={signedIn} onBack={() => setStep(null)} />
      </AuthShell>
    );
  }

  return (
    <AuthShell page={page} notice={passwordChanged ? <Alert severity="success" role="status">Your password was changed. Sign in with the new one.</Alert> : notice} {...signInWords(page)}>
      <form onSubmit={(event) => { if (isSubmitting) event.preventDefault(); else void onSubmit(event); }} noValidate>
        <Stack spacing={3}>
          <FormError>{formError}</FormError>
          {!formError && <GoogleProblem>{google.problem}</GoogleProblem>}
          <AuthField label="Email" type="email" autoComplete="username" autoFocus inputProps={{ inputMode: 'email', autoCapitalize: 'none', spellCheck: false }} {...register('email')} error={errors.email?.message} />
          <PasswordField label="Password" autoComplete="current-password" {...register('password')} error={errors.password?.message} />
          <FieldLink><AuthLink to={base ? `${base}/forgot` : '/forgot-password'}>Forgot password?</AuthLink></FieldLink>
          <SubmitButton busy={isSubmitting} busyLabel="Signing in…" color={page?.brandColor}>Sign in</SubmitButton>
          {ways?.google && <GoogleButton next={next} page={base?.replace('/login/', '') ?? null} />}
          {!base && ways?.company && <FormNote>Is your company new here? <AuthLink to="/signup/company">Set it up</AuthLink></FormNote>}
          {page?.showSignUp !== false && (
            <FormNote>Invited, but no account yet? <AuthLink to={`${base ?? ''}/signup${keepNext}`}>Create an account</AuthLink></FormNote>
          )}
        </Stack>
      </form>
    </AuthShell>
  );
}
