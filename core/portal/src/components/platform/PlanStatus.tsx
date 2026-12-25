import { Alert, Chip } from '@mui/material';
import type { SubscriptionView } from '../../../server/platform/plans.ts';
import { formatDate } from '../../dates.tsx';
import type { MyPlan } from './shared.tsx';

const STATUS = {
  trial: { label: 'Trial', color: 'info' }, active: { label: 'Active', color: 'success' }, pastDue: { label: 'Payment is late', color: 'warning' }, cancelled: { label: 'Cancelled', color: 'default' },
} as const;

export function PlanChip({ status, endsAt }: Readonly<Pick<SubscriptionView, 'status' | 'endsAt'>>) {
  if (endsAt !== null && endsAt <= Date.now()) return <Chip size="small" variant="outlined" color="error" label="Ended" />;
  return <Chip size="small" variant="outlined" {...STATUS[status]} />;
}

/** For the people of an organization: why nothing opens, or that it soon will not. */
export function PlanEnded({ plan }: Readonly<{ plan: MyPlan | null }>) {
  if (plan?.endsAt == null) return null;
  const day = formatDate(plan.endsAt);
  if (plan.ended) return <Alert severity="warning" sx={{ mb: 2 }}>The {plan.name} plan of this organization ended on {day}. Its portals open again when an owner or admin has changed the plan.</Alert>;
  const words = { trial: `This is a trial of the ${plan.name} plan`, active: `The ${plan.name} plan is active`, pastDue: `A payment for the ${plan.name} plan is late. It stays open`, cancelled: `The ${plan.name} plan was cancelled. It stays open` };
  return <Alert severity={plan.status === 'pastDue' ? 'warning' : 'info'} sx={{ mb: 2 }}>{words[plan.status]} until {day}.</Alert>;
}
