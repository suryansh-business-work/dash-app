import { Alert, Button, Card, CardContent, FormControlLabel, Skeleton, Stack, Switch, TextField, Typography } from '@mui/material';
import { useEffect, useMemo, useState } from 'react';
import { Controller } from 'react-hook-form';
import { useParams, useSearchParams } from 'react-router-dom';
import type { Plan } from '../../server/platform/planRules.ts';
import type { BillingView } from '../../server/platform/billing.ts';
import type { AssignInput } from '../../server/platform/planSchemas.ts';
import { api, useApi } from '../api.ts';
import { useIsAdmin } from '../auth.tsx';
import { BackLink } from '../components/account/BackLink.tsx';
import { ChoiceField } from '../components/account/ChoiceField.tsx';
import { useAccountForm } from '../components/account/useAccountForm.ts';
import { FormError } from '../components/login/fields.tsx';
import { Page } from '../components/Page.tsx';
import { ChoosePlanCard, OnlinePaymentCard, PaymentsCard } from '../components/platform/Billing.tsx';
import { PlanFacts } from '../components/platform/PlanFacts.tsx';
import { PlanChip } from '../components/platform/PlanStatus.tsx';
import type { Catalog } from '../components/platform/shared.tsx';
import { formatDate } from '../dates.tsx';
import { assignForm } from '../forms/plan.ts';

/** The plan of an organization: what it allows and until when. Its owners and admins read it, super-admins change it. */
export function OrgPlanPage({ back }: Readonly<{ back: string }>) {
  const { slug = '' } = useParams();
  const admin = useIsAdmin();
  const path = `/platform/orgs/${encodeURIComponent(slug)}/plan`;
  const { data, error, reload, setData } = useApi<BillingView>(path);
  const plans = useApi<Plan[]>(admin ? '/platform/plans' : null);
  const { data: catalog } = useApi<Catalog>('/platform/catalog');
  const names = useMemo(() => new Map(catalog?.apps.map((app) => [app.id, app.name])), [catalog]);
  const [saved, setSaved] = useState(false);
  const paid = useSearchParams()[0].get('paid') === '1';
  const waiting = paid && data !== null && !data.subscription?.online;
  const [looks, setLooks] = useState(0);
  // The service tells the server about the payment a moment after it sends the person back.
  useEffect(() => {
    if (!waiting || looks >= 20) return;
    const timer = setTimeout(() => void reload().then(() => setLooks((n) => n + 1)), 3000);
    return () => clearTimeout(timer);
  }, [waiting, looks, reload]);
  return (
    <Page width="form" title="Plan" back={<BackLink to={`${back}/${slug}`}>{data?.org.name ?? 'Back'}</BackLink>} description="How many people the organization can have, which portals open, and its AI spending.">
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={240} />}
      {saved && <Alert severity="success" role="status">The plan was saved and the portals are being told.</Alert>}
      {waiting && <Alert severity="info" role="status">{looks < 20 ? 'Thank you. We are waiting for the payment service to confirm the payment.' : 'The payment service has not confirmed the payment yet. It can take a few minutes: the plan starts by itself.'}</Alert>}
      {data && <CurrentPlan view={data} names={names} />}
      {data?.subscription?.online && <OnlinePaymentCard plan={data.subscription} online={data.subscription.online} path={path} onChanged={setData} />}
      {data && <ChoosePlanCard view={data} path={path} names={names} />}
      {data && data.payments.length > 0 && <PaymentsCard payments={data.payments} />}
      {data && plans.data && <AssignCard key={data.version} view={data} plans={plans.data} path={path} onSaved={(view) => { setData(view); setSaved(true); }} />}
    </Page>
  );
}

function CurrentPlan({ view, names }: Readonly<{ view: BillingView; names: Map<string, string> }>) {
  const plan = view.subscription;
  if (!plan) return <Alert severity="info">{view.org.name} has no plan, so it has no limits: {view.people} {view.people === 1 ? 'person' : 'people'}, every portal, no AI cap.</Alert>;
  const over = plan.endsAt !== null && plan.endsAt <= Date.now();
  return (
    <Card>
      <CardContent>
        <Stack spacing={2}>
          <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <Typography variant="h6" component="h3">{plan.name}</Typography>
            <PlanChip status={plan.status} endsAt={plan.endsAt} />
          </Stack>
          {plan.endsAt !== null && <Typography>{over ? `Ended on ${formatDate(plan.endsAt)}. Its portals are closed.` : `Open until ${formatDate(plan.endsAt)}.`}</Typography>}
          <PlanFacts limits={plan} people={view.people} names={names} />
        </Stack>
      </CardContent>
    </Card>
  );
}

function AssignCard({ view, plans, path, onSaved }: Readonly<{ view: BillingView; plans: Plan[]; path: string; onSaved: (view: BillingView) => void }>) {
  const now = view.subscription;
  const { form, field, problem, busy, onSubmit } = useAccountForm<AssignInput>(
    assignForm, { plan: now?.plan ?? '', trial: now?.status === 'trial', lastDay: '', version: view.version },
    async (values) => onSaved(await api<BillingView>(path, { method: 'PUT', body: values })),
  );
  const chosen = plans.find((plan) => plan.id === form.watch('plan'));
  const trial = form.watch('trial');
  return (
    <Card>
      <CardContent>
        <form onSubmit={onSubmit} noValidate>
          <Stack spacing={2.5}>
            <Typography variant="h6" component="h3">Give it a plan</Typography>
            <ChoiceField label="Plan" choices={[{ value: '', label: 'No plan: no limits' }, ...plans.map((plan) => ({ value: plan.id, label: plan.name }))]} {...field('plan')} />
            {chosen && (
              <>
                <Controller control={form.control} name="trial" render={({ field: { value, onChange } }) => (
                  <FormControlLabel sx={{ minHeight: 44 }} control={<Switch checked={value} onChange={(_, on) => onChange(on)} />} label="As a trial" />
                )} />
                <TextField label="Last day" type="date" slotProps={{ inputLabel: { shrink: true } }} {...field('lastDay', trial ? `Empty: ${chosen.trialDays} days from now` : 'Empty: it goes on until you change it')} />
                <Typography variant="body2" color="text.secondary">After the last day the portals of the organization stay closed for its people until it has a plan again.</Typography>
              </>
            )}
            <FormError>{problem}</FormError>
            <Stack direction="row"><Button type="submit" variant="contained" disabled={busy || (!chosen && !now)}>{busy ? 'Saving…' : 'Save'}</Button></Stack>
          </Stack>
        </form>
      </CardContent>
    </Card>
  );
}
