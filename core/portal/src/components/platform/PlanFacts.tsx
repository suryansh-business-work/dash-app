import { Box, Typography } from '@mui/material';
import type { ReactNode } from 'react';
import { priceText, type Limits, type Plan } from '../../../server/platform/planRules.ts';

const money = (amount: number) => new Intl.NumberFormat(navigator.language, { style: 'currency', currency: 'USD' }).format(amount);

function Fact({ name, children }: Readonly<{ name: string; children: ReactNode }>) {
  return (
    <Box sx={{ display: 'flex', flexWrap: 'wrap', columnGap: 1.5 }}>
      <Typography component="dt" variant="body2" color="text.secondary" sx={{ minWidth: 96 }}>{name}</Typography>
      <Typography component="dd" variant="body2" sx={{ m: 0, flex: '1 1 160px', overflowWrap: 'anywhere' }}>{children}</Typography>
    </Box>
  );
}

/** What a plan allows, in words. `people`: how many there are now. */
export function PlanFacts({ limits, people, names }: Readonly<{ limits: Limits; people?: number; names: Map<string, string> }>) {
  const { seats, portals, aiMonthlyUsd } = limits;
  const allowed = seats === null ? 'No limit' : `Up to ${seats}`;
  return (
    <Box component="dl" sx={{ m: 0, display: 'grid', gap: 0.75 }}>
      <Fact name="People">{people === undefined ? allowed : seats === null ? `${people}, no limit` : `${people} of ${seats}`}</Fact>
      <Fact name="Portals">{portals === null ? 'All of them' : portals.map((id) => names.get(id) ?? id).join(', ')}</Fact>
      <Fact name="AI">{aiMonthlyUsd === null ? 'No cap' : `${money(aiMonthlyUsd)} a month`}</Fact>
    </Box>
  );
}

export function planPrices(plan: Pick<Plan, 'prices' | 'interval'>): string {
  if (plan.prices.length === 0) return 'No price yet';
  return plan.prices.map((price) => (price.amount === 0 ? `Free (${price.currency})` : priceText(price, plan.interval, navigator.language))).join(' · ');
}
