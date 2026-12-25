import Add from '@mui/icons-material/Add';
import { Alert, Box, Button, Card, CardContent, Chip, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, Skeleton, Stack, Typography } from '@mui/material';
import { useMemo, useState } from 'react';
import type { Plan } from '../../server/platform/planRules.ts';
import { api, useApi } from '../api.ts';
import { CardGrid, Page } from '../components/Page.tsx';
import { PlanDialog } from '../components/platform/PlanDialog.tsx';
import { PlanFacts, planPrices } from '../components/platform/PlanFacts.tsx';
import { CompanyDoor } from '../components/platform/CompanyDoor.tsx';
import type { Catalog } from '../components/platform/shared.tsx';

type Row = Plan & { organizations: number };

function DeletePlan({ plan, onClose, onDone }: Readonly<{ plan: Row; onClose: () => void; onDone: () => void }>) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async () => {
    setBusy(true);
    try {
      await api(`/platform/plans/${plan.id}`, { method: 'DELETE' });
      onDone();
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : 'Could not delete the plan');
      setBusy(false);
    }
  };
  return (
    <Dialog open onClose={() => !busy && onClose()} fullWidth maxWidth="xs" aria-labelledby="delete-plan-title">
      <DialogTitle id="delete-plan-title">Delete {plan.name}?</DialogTitle>
      <DialogContent>
        <DialogContentText>Nobody has this plan. It cannot be brought back.</DialogContentText>
        {error && <Alert severity="error" sx={{ mt: 2 }}>{error}</Alert>}
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose} disabled={busy}>Cancel</Button>
        <Button variant="contained" color="error" disabled={busy} onClick={() => void run()}>Delete</Button>
      </DialogActions>
    </Dialog>
  );
}

/** What organizations can pay for. Super-admins only. */
export function PlansPage() {
  const { data, error, reload } = useApi<Row[]>('/platform/plans');
  const { data: catalog } = useApi<Catalog>('/platform/catalog');
  const [open, setOpen] = useState<{ plan: Row | null } | null>(null);
  const [deleting, setDeleting] = useState<Row | null>(null);
  const names = useMemo(() => new Map(catalog?.apps.map((app) => [app.id, app.name])), [catalog]);
  const done = () => {
    setOpen(null);
    setDeleting(null);
    void reload();
  };
  return (
    <Page
      title="Plans" description="What an organization pays and what it may use. You give one to an organization on its own page; without a plan it has no limits."
      actions={<Button variant="contained" startIcon={<Add />} disabled={!catalog} onClick={() => setOpen({ plan: null })}>New plan</Button>}
    >
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={240} />}
      {data?.length === 0 && <Alert severity="info">There are no plans yet, so no organization has limits.</Alert>}
      <CardGrid sx={{ alignItems: 'start' }}>
        {data?.map((plan) => (
          <Card key={plan.id}>
            <CardContent>
              <Stack spacing={1.5}>
                <Box sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1 }}>
                  <Typography variant="h6" component="h3" sx={{ flexGrow: 1, overflowWrap: 'anywhere' }}>{plan.name}</Typography>
                  <Chip size="small" variant="outlined" label={plan.offered ? 'Offered' : 'Not offered'} color={plan.offered ? 'success' : 'default'} />
                </Box>
                {plan.description && <Typography variant="body2" color="text.secondary">{plan.description}</Typography>}
                <Typography>{planPrices(plan)}</Typography>
                <PlanFacts limits={plan} names={names} />
                <Typography variant="body2" color="text.secondary">
                  {plan.trialDays ? `${plan.trialDays} days to try it` : 'No trial'} · {plan.organizations} organization{plan.organizations === 1 ? '' : 's'}
                </Typography>
                <Stack direction="row" spacing={1}>
                  <Button variant="outlined" disabled={!catalog} aria-label={`Change ${plan.name}`} onClick={() => setOpen({ plan })}>Change</Button>
                  {plan.organizations === 0 && <Button color="error" aria-label={`Delete ${plan.name}`} onClick={() => setDeleting(plan)}>Delete</Button>}
                </Stack>
              </Stack>
            </CardContent>
          </Card>
        ))}
      </CardGrid>
      <CompanyDoor />
      {open && catalog && <PlanDialog plan={open.plan} catalog={catalog} onClose={() => setOpen(null)} onSaved={done} />}
      {deleting && <DeletePlan plan={deleting} onClose={() => setDeleting(null)} onDone={done} />}
    </Page>
  );
}
