import { Alert, Box, Radio, RadioGroup, Stack, Typography } from '@mui/material';
import { useEffect, useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import type { SignUpStep } from '../../server/account/signUp.ts';
import type { CompanyInput } from '../../server/platform/companySchemas.ts';
import type { CompanyRules } from '../../server/platform/companySignUp.ts';
import type { Plan } from '../../server/platform/planRules.ts';
import { api, ApiError, useApi } from '../api.ts';
import { useAuth } from '../auth.tsx';
import { AuthShell } from '../components/AuthShell.tsx';
import { AuthField, AuthLink, FormError, FormNote, PasswordField, SubmitButton } from '../components/login/fields.tsx';
import { SignUpCodeForm } from '../components/login/SignUpCodeForm.tsx';
import { submitError } from '../components/login/submitError.ts';
import { planPrices } from '../components/platform/PlanFacts.tsx';
import { Terms } from '../components/profile/PrivacyTab.tsx';
import { checkWith } from '../forms/check.ts';
import { companyForm } from '../forms/company.ts';

/** A company starts by itself: its name, its first person and the plan it tries. Then the code from the email. */
export function CompanySignUpPage() {
  const { refresh } = useAuth();
  const { data: rules, error } = useApi<CompanyRules>('/auth/company');
  const { data: terms } = useApi<{ minAge: number; termsUrl: string; privacyUrl: string }>('/auth/signup-rules');
  const [step, setStep] = useState<SignUpStep['verify'] | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [asksAge, setAsksAge] = useState(false);
  const [failed, setFailed] = useState<{ error: unknown } | null>(null);
  const showAge = asksAge || (terms?.minAge ?? 0) > 0;
  const { register, control, handleSubmit, setError, formState: { errors, isSubmitting } } = useForm<CompanyInput>({
    resolver: checkWith(companyForm), defaultValues: { company: '', name: '', email: '', password: '', dob: '', plan: '' },
  });
  // Shown after the next render, when the field it is about is on the page.
  useEffect(() => {
    if (failed) submitError(failed.error, ['company', 'name', 'email', 'password', 'dob', 'plan'], setError, setFormError);
  }, [failed, setError]);
  const showError = (problem: unknown) => {
    if (problem instanceof ApiError && problem.fields.dob) setAsksAge(true);
    setFailed({ error: problem });
  };
  const onSubmit = handleSubmit(async (values) => {
    setFormError(null);
    try {
      setStep((await api<SignUpStep>('/auth/company', { method: 'POST', body: values })).verify);
    } catch (problem) {
      showError(problem);
    }
  });

  if (step) {
    return (
      <AuthShell title="Check your email" subtitle="Enter the code to show that this address is yours. Then your company is set up.">
        <SignUpCodeForm path="/auth/company" submit="Set up my company" step={step} onDone={refresh} onBack={(problem) => { setStep(null); if (problem) showError(problem); }} />
      </AuthShell>
    );
  }
  if (!rules?.open) {
    return (
      <AuthShell title="Set up your company" subtitle={rules || error ? 'This is not open at the moment.' : 'One moment…'}>
        {(rules || error) && <Alert severity="info">New companies cannot sign up here at the moment. If your organization invited you, <AuthLink to="/signup">create your account</AuthLink>.</Alert>}
      </AuthShell>
    );
  }
  return (
    <AuthShell title="Set up your company" subtitle="Try it first: nothing to pay, and no card.">
      <form onSubmit={(event) => { if (isSubmitting) event.preventDefault(); else void onSubmit(event); }} noValidate>
        <Stack spacing={3}>
          <FormError>{formError}</FormError>
          <AuthField label="Company name" autoComplete="organization" autoFocus {...register('company')} error={errors.company?.message} />
          <AuthField label="Your full name" autoComplete="name" {...register('name')} error={errors.name?.message} />
          <AuthField label="Work email" type="email" autoComplete="username" inputProps={{ inputMode: 'email', autoCapitalize: 'none', spellCheck: false }} {...register('email')} error={errors.email?.message} />
          <PasswordField label="Password" autoComplete="new-password" {...register('password')} error={errors.password?.message} hint="At least 8 characters." />
          {showAge && <AuthField label="Date of birth" type="date" autoComplete="bday" {...register('dob')} error={errors.dob?.message} />}
          <Controller control={control} name="plan" render={({ field }) => <PlanChoice plans={rules.plans} value={field.value} onChange={field.onChange} error={errors.plan?.message} />} />
          {(terms?.termsUrl || terms?.privacyUrl) && <FormNote>By going on you agree to the <Terms termsUrl={terms.termsUrl} privacyUrl={terms.privacyUrl} />.</FormNote>}
          <SubmitButton busy={isSubmitting} busyLabel="Sending the code…">Go on</SubmitButton>
          <FormNote>Already have an account? <AuthLink to="/signin">Sign in</AuthLink></FormNote>
        </Stack>
      </form>
    </AuthShell>
  );
}

function PlanChoice({ plans, value, onChange, error }: Readonly<{ plans: Plan[]; value: string; onChange: (id: string) => void; error: string | undefined }>) {
  return (
    <Box component="fieldset" aria-describedby={error ? 'plan-error' : undefined} sx={{ m: 0, p: 0, border: 0, minWidth: 0 }}>
      <Typography component="legend" sx={{ fontWeight: 600, mb: 1 }}>Plan</Typography>
      <RadioGroup value={value} onChange={(_, id) => onChange(id)} name="plan">
        <Stack spacing={1}>
          {plans.map((plan) => (
            <Box key={plan.id} component="label" sx={{ display: 'flex', alignItems: 'flex-start', gap: 1, p: 1.5, border: 1, borderColor: value === plan.id ? 'primary.main' : 'divider', borderRadius: 1, cursor: 'pointer' }}>
              <Radio value={plan.id} sx={{ p: 0.5 }} slotProps={{ input: { 'aria-label': plan.name } }} />
              <Box sx={{ minWidth: 0 }}>
                <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{plan.name}</Typography>
                {plan.description && <Typography variant="body2" color="text.secondary">{plan.description}</Typography>}
                <Typography variant="body2">{plan.trialDays} days free, then {planPrices(plan)}{plan.seats !== null && `. Up to ${plan.seats} people`}</Typography>
              </Box>
            </Box>
          ))}
        </Stack>
      </RadioGroup>
      {error && <Typography id="plan-error" variant="body2" color="error" sx={{ mt: 1 }}>{error}</Typography>}
    </Box>
  );
}
