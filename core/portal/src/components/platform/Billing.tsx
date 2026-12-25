import { Alert, Box, Button, Card, CardContent, Chip, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, Link, Radio, RadioGroup, Stack, Typography } from '@mui/material';
import { useState } from 'react';
import type { BillingView, PaymentLine } from '../../../server/platform/billing.ts';
import { PLAN_CURRENCIES, priceText, type PlanCurrency } from '../../../server/platform/planRules.ts';
import type { SubscriptionView } from '../../../server/platform/plans.ts';
import { api } from '../../api.ts';
import { formatDate } from '../../dates.tsx';
import { ChoiceField } from '../account/ChoiceField.tsx';
import { PlanFacts, planPrices } from './PlanFacts.tsx';

const SERVICES = { stripe: 'Stripe', razorpay: 'Razorpay' } as const;
const money = (amount: number, currency: string) => (PLAN_CURRENCIES.includes(currency as PlanCurrency) ? priceText({ currency: currency as PlanCurrency, amount }, undefined, navigator.language) : `${amount} ${currency}`);

/** Runs one request at a time and keeps what went wrong, without the name of the field in front. */
function useAction() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    try {
      await action();
    } catch (error) {
      setProblem(error instanceof Error ? error.message.replace(/^\w+: /, '') : 'This did not work. Try again.');
    } finally {
      setBusy(false);
    }
  };
  return { busy, problem, run };
}

const goTo = ({ url }: { url: string }) => window.location.assign(url);

type OnlineProps = Readonly<{ plan: SubscriptionView; online: NonNullable<SubscriptionView['online']>; path: string; onChanged: (view: BillingView) => void }>;

/** What is paid online now: change the card, or cancel. */
export function OnlinePaymentCard({ plan, online, path, onChanged }: OnlineProps) {
  const { busy, problem, run } = useAction();
  const [asking, setAsking] = useState(false);
  const going = !online.cancelling && plan.status !== 'cancelled';
  const cancel = () => run(async () => {
    onChanged(await api<BillingView>(`${path}/cancel`, { method: 'POST' }));
    setAsking(false);
  });
  return (
    <Card>
      <CardContent>
        <Stack spacing={2}>
          <Typography variant="h6" component="h3">Payment</Typography>
          {plan.status === 'pastDue' && <Alert severity="warning">The last payment did not go through. Change the card{plan.endsAt !== null && ` before ${formatDate(plan.endsAt)}`}, or the portals close.</Alert>}
          <Typography>{money(online.amount, online.currency)} a {online.interval} through {SERVICES[online.provider]}{going ? '.' : '. It was cancelled and is not paid again.'}</Typography>
          {!asking && problem && <Alert severity="error">{problem}</Alert>}
          {going && (
            <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
              <Button variant="outlined" disabled={busy} onClick={() => void run(async () => goTo(await api<{ url: string }>(`${path}/manage`, { method: 'POST' })))}>Change the card</Button>
              <Button color="error" disabled={busy} onClick={() => setAsking(true)}>Cancel the plan</Button>
            </Stack>
          )}
        </Stack>
      </CardContent>
      <Dialog open={asking} onClose={() => !busy && setAsking(false)} fullWidth maxWidth="xs" aria-labelledby="cancel-plan-title">
        <DialogTitle id="cancel-plan-title">Cancel the {plan.name} plan?</DialogTitle>
        <DialogContent>
          <DialogContentText>It is not paid again. Everything stays open to the end of what is paid; then the portals close for the people of the organization. Nothing is deleted.</DialogContentText>
          {problem && <Alert severity="error" sx={{ mt: 2 }}>{problem}</Alert>}
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setAsking(false)} disabled={busy}>Keep it</Button>
          <Button variant="contained" color="error" onClick={() => void cancel()} disabled={busy}>Cancel the plan</Button>
        </DialogActions>
      </Dialog>
    </Card>
  );
}

/** The plans on offer, to pay on the page of a payment service. Not there while no service is set up. */
export function ChoosePlanCard({ view, path, names }: Readonly<{ view: BillingView; path: string; names: Map<string, string> }>) {
  const { busy, problem, run } = useAction();
  const { subscription: now, services } = view;
  const paying = now?.online && !now.online.cancelling && now.status !== 'cancelled' ? now.plan : null;
  const plans = view.plans.filter((plan) => plan.id !== paying && plan.prices.some((price) => price.amount > 0));
  const [chosen, setChosen] = useState('');
  const plan = plans.find(({ id }) => id === chosen);
  const currencies = plan?.prices.filter((price) => price.amount > 0).map((price) => price.currency) ?? [];
  const [wanted, setWanted] = useState<string>('');
  const currency = currencies.find((code) => code === wanted) ?? currencies[0];
  if (services.length === 0 || plans.length === 0) return null;
  const pay = (provider: string) => run(async () => goTo(await api<{ url: string }>(`${path}/checkout`, { method: 'POST', body: { plan: chosen, currency, provider } })));
  return (
    <Card>
      <CardContent>
        <Stack spacing={2}>
          <Typography variant="h6" component="h3">{paying ? 'Change the plan' : 'Choose a plan'}</Typography>
          {paying && <Typography variant="body2" color="text.secondary">The new plan starts, and is paid, right away. The one you have ends then, and the rest of it is not paid back.</Typography>}
          <RadioGroup value={chosen} onChange={(_, id) => setChosen(id)} aria-label="Plans" name="plan">
            <Stack spacing={1}>
              {plans.map((option) => (
                <Box key={option.id} component="label" sx={{ display: 'flex', alignItems: 'flex-start', gap: 1, p: 1.5, border: 1, borderColor: chosen === option.id ? 'primary.main' : 'divider', borderRadius: 1, cursor: 'pointer' }}>
                  <Radio value={option.id} sx={{ p: 0.5 }} slotProps={{ input: { 'aria-label': option.name } }} />
                  <Stack spacing={0.75} sx={{ minWidth: 0 }}>
                    <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{option.name}</Typography>
                    <Typography variant="body2">{planPrices(option)}</Typography>
                    {option.description && <Typography variant="body2" color="text.secondary">{option.description}</Typography>}
                    <PlanFacts limits={option} names={names} />
                  </Stack>
                </Box>
              ))}
            </Stack>
          </RadioGroup>
          {currencies.length > 1 && <ChoiceField label="Currency" value={currency} onChange={(event) => setWanted(event.target.value)} choices={currencies.map((value) => ({ value, label: value }))} />}
          {problem && <Alert severity="error">{problem}</Alert>}
          <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
            {services.map(({ id, name }) => <Button key={id} variant="contained" disabled={busy || !plan} onClick={() => void pay(id)}>Pay with {name}</Button>)}
          </Stack>
          <Typography variant="body2" color="text.secondary">You pay on the page of the payment service. DashApp never sees the card.</Typography>
        </Stack>
      </CardContent>
    </Card>
  );
}

export function PaymentsCard({ payments }: Readonly<{ payments: PaymentLine[] }>) {
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 1 }}>Payments</Typography>
        <Stack component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {payments.map((payment) => (
            <Box component="li" key={payment.id} sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1.5, py: 1.5, borderTop: 1, borderColor: 'divider' }}>
              <Typography sx={{ flex: '1 1 120px' }}>{formatDate(payment.at)}</Typography>
              <Typography sx={{ fontWeight: 600 }}>{money(payment.amount, payment.currency)}</Typography>
              <Chip size="small" variant="outlined" color={payment.paid ? 'success' : 'error'} label={payment.paid ? 'Paid' : 'Failed'} />
              {payment.url && <Link href={payment.url} target="_blank" rel="noreferrer" sx={{ minHeight: 44, display: 'inline-flex', alignItems: 'center' }}>Invoice</Link>}
            </Box>
          ))}
        </Stack>
      </CardContent>
    </Card>
  );
}
