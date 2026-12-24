/** The monthly AI budget of the whole organization: how much is used, and setting, changing or taking it away. */
import { Card, FormDialog, FormText, notifySuccess, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { setBudget, type Budget } from './api.ts';
import { DECIMAL, StateChip, usd, when } from './common.tsx';
import { budgetSchema } from './schemas.ts';

function BudgetDialog({ budget, onDone, onClose }: Readonly<{ budget: Budget; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(budgetSchema, {
    defaultValues: { limitUsd: budget.limitUsd, warnPercent: budget.warnPercent },
    onSubmit: async (body) => {
      await setBudget(org.slug, body);
      notifySuccess(body.limitUsd === null ? 'The budget is taken away.' : 'Budget saved.');
      onDone();
    },
  });
  return (
    <FormDialog
      title="AI budget of the organization"
      description="It counts everything AI costs the organization in a calendar month. When it is used up, AI stops for everybody."
      onClose={onClose}
      form={form}
    >
      <FormText name="limitUsd" label="USD per month" hint="Empty: no budget for the organization." slotProps={DECIMAL} />
      <FormText name="warnPercent" label="Warn at (%)" hint="Owners and admins get an email when this much of the budget is used, and one when all of it is." required />
    </FormDialog>
  );
}

/** Where the budget stands this month. `stops` is off while limits stop nobody. */
export function BudgetCard({ budget: b, stops, onChanged }: Readonly<{ budget: Budget; stops: boolean; onChanged: () => void }>) {
  const [open, setOpen] = useState(false);
  const none = b.limitUsd === null;
  return (
    <Card
      title="Monthly budget of the organization"
      action={<Button size="small" variant="outlined" color="inherit" onClick={() => setOpen(true)}>{none ? 'Set a budget' : 'Change the budget'}</Button>}
    >
      <Stack spacing={1}>
        {none ? <Typography variant="body2" color="text.secondary">No budget is set. Only the allowances below stop AI.</Typography> : (
          <>
            {stops && b.state === 'reached' && <Alert severity="error">The budget is used up. AI has stopped for everybody until the month ends or you raise the budget.</Alert>}
            {stops && b.state === 'near' && <Alert severity="warning">The budget is nearly used up. AI stops for everybody when nothing is left.</Alert>}
            <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
              <Typography variant="body2">{`${usd(b.usedUsd)} of ${usd(b.limitUsd)}`}</Typography>
              <StateChip state={b.state} />
            </Stack>
            <LinearProgress variant="determinate" value={Math.min(100, b.percent)} color={b.state === 'reached' ? 'error' : b.state === 'near' ? 'warning' : 'primary'} aria-label={`${b.percent}% of the budget used`} />
            <Typography variant="caption" color="text.secondary">{`A warning goes out at ${b.warnPercent}%. Starts again ${when(b.resetsAt)}.`}</Typography>
          </>
        )}
      </Stack>
      {open && <BudgetDialog budget={b} onClose={() => setOpen(false)} onDone={() => { setOpen(false); onChanged(); }} />}
    </Card>
  );
}
