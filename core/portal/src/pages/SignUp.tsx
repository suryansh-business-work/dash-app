import { Stack } from '@mui/material';
import { useEffect, useState } from 'react';
import { useForm } from 'react-hook-form';
import { useSearchParams } from 'react-router-dom';
import type { SignUpStep } from '../../server/account/signUp.ts';
import type { SignUpInput } from '../../server/authSchemas.ts';
import type { CompanyRules } from '../../server/platform/companySignUp.ts';
import { api, ApiError, useApi, type PublicUser } from '../api.ts';
import { safeNext, useAuth } from '../auth.tsx';
import { AuthShell } from '../components/AuthShell.tsx';
import { AuthField, AuthLink, FormError, FormNote, PasswordField, SubmitButton } from '../components/login/fields.tsx';
import { SignUpCodeForm } from '../components/login/SignUpCodeForm.tsx';
import { submitError } from '../components/login/submitError.ts';
import { Terms } from '../components/profile/PrivacyTab.tsx';
import { signUpForm } from '../forms/auth.ts';
import { checkWith } from '../forms/check.ts';
import type { AuthPageProps } from './SignIn.tsx';

export function SignUpPage({ base, page, notice }: AuthPageProps) {
  const { refresh } = useAuth();
  const [params] = useSearchParams();
  const next = params.get('next');
  const keepNext = next ? `?next=${encodeURIComponent(next)}` : '';
  const [formError, setFormError] = useState<string | null>(null);
  const { data: rules } = useApi<{ minAge: number; termsUrl: string; privacyUrl: string }>('/auth/signup-rules');
  const { data: company } = useApi<CompanyRules>(base ? null : '/auth/company');
  // An organization can ask for an age of its own; the server says so once it knows the email.
  const [asksAge, setAsksAge] = useState(false);
  const [step, setStep] = useState<SignUpStep['verify'] | null>(null);
  /** What went wrong. Shown after the next render, when the field it is about is on the page: the age, or all of them after the code. */
  const [failed, setFailed] = useState<{ error: unknown } | null>(null);
  const showAge = asksAge || (rules?.minAge ?? 0) > 0;
  const { register, handleSubmit, setError, formState: { errors, isSubmitting } } = useForm<SignUpInput>({
    resolver: checkWith(signUpForm),
    defaultValues: { name: '', email: '', password: '', dob: '' },
  });

  const showError = (error: unknown) => {
    if (error instanceof ApiError && error.fields.dob) setAsksAge(true);
    setFailed({ error });
  };
  useEffect(() => {
    if (failed) submitError(failed.error, ['name', 'email', 'password', 'dob'], setError, setFormError);
  }, [failed, setError]);

  const signedUp = async () => {
    const target = safeNext(next);
    // The same as after signing in (SignIn.tsx).
    if (target?.kind === 'server' && !base) window.location.assign(target.to);
    else await refresh();
  };

  const onSubmit = handleSubmit(async (values) => {
    setFormError(null);
    try {
      const reply = await api<PublicUser | SignUpStep>('/auth/signup', { method: 'POST', body: values });
      if ('verify' in reply) setStep(reply.verify);
      else await signedUp();
    } catch (error) {
      showError(error);
    }
  });

  if (step) {
    return (
      <AuthShell page={page} title="Check your email" subtitle="Enter the code to show that this address is yours. Then your account is made.">
        <SignUpCodeForm step={step} color={page?.brandColor} onDone={signedUp} onBack={(error) => { setStep(null); if (error) showError(error); }} />
      </AuthShell>
    );
  }

  return (
    <AuthShell
      page={page} notice={notice} title="Create your account"
      subtitle={`Use the email ${page?.name ?? 'your organization'} invited. You will see ${page ? 'the' : 'its'} portals after signing up.`}
    >
      <form onSubmit={(event) => { if (isSubmitting) event.preventDefault(); else void onSubmit(event); }} noValidate>
        <Stack spacing={3}>
          <FormError>{formError}</FormError>
          <AuthField label="Full name" autoComplete="name" autoFocus {...register('name')} error={errors.name?.message} />
          <AuthField label="Email" type="email" autoComplete="username" inputProps={{ inputMode: 'email', autoCapitalize: 'none', spellCheck: false }} {...register('email')} error={errors.email?.message} />
          <PasswordField label="Password" autoComplete="new-password" {...register('password')} error={errors.password?.message} hint="At least 8 characters." />
          {showAge && <AuthField label="Date of birth" type="date" autoComplete="bday" {...register('dob')} error={errors.dob?.message} hint={rules?.minAge ? `You must be at least ${rules.minAge}.` : 'This organization has a minimum age.'} />}
          {(rules?.termsUrl || rules?.privacyUrl) && <FormNote>By creating an account you agree to the <Terms termsUrl={rules.termsUrl} privacyUrl={rules.privacyUrl} />.</FormNote>}
          <SubmitButton busy={isSubmitting} busyLabel="Creating account…" color={page?.brandColor}>Create account</SubmitButton>
          {!base && company?.open && <FormNote>Is your company new here? <AuthLink to="/signup/company">Set it up</AuthLink></FormNote>}
          <FormNote>Already have an account? <AuthLink to={`${base ?? '/signin'}${keepNext}`}>Sign in</AuthLink></FormNote>
        </Stack>
      </form>
    </AuthShell>
  );
}
