import { Alert, Box, Button, Card, CardContent, Chip, FormControlLabel, Skeleton, Stack, Switch, TextField, Typography } from '@mui/material';
import { Controller } from 'react-hook-form';
import type { DeletionList } from '../../server/account/deletion.ts';
import type { PolicyInput } from '../../server/account/schemas.ts';
import { api, useApi } from '../api.ts';
import { BackLink } from '../components/account/BackLink.tsx';
import { useAccountForm } from '../components/account/useAccountForm.ts';
import { FormError } from '../components/login/fields.tsx';
import { Page } from '../components/Page.tsx';
import { formatDate, formatDateTime } from '../dates.tsx';
import { policyForm } from '../forms/account.ts';

const STATUS = {
  waiting: { label: 'Waiting', color: 'warning' }, working: { label: 'Being deleted', color: 'warning' }, blocked: { label: 'Held back', color: 'error' },
  cancelled: { label: 'Taken back', color: 'default' }, done: { label: 'Deleted', color: 'success' },
} as const;

/** The rules for every account, and who asked to be deleted. Super-admins only. */
export function AccountRulesPage() {
  const policy = useApi<PolicyInput>('/platform/accounts/policy');
  const deletions = useApi<DeletionList>('/platform/accounts/deletions');
  const error = policy.error ?? deletions.error;
  return (
    <Page width="form" title="Account rules" back={<BackLink to="/config?tab=settings">Configuration</BackLink>} description="Minimum age, terms and deleting an account. All of it is off until you turn it on.">
      {error && <Alert severity="error" action={<Button onClick={() => void Promise.all([policy.reload(), deletions.reload()])}>Retry</Button>}>{error}</Alert>}
      {!policy.data && !error && <Skeleton variant="rounded" height={480} />}
      {policy.data && <PolicyForm key={policy.data.version} policy={policy.data} onSaved={policy.setData} />}
      {deletions.data && <Deletions list={deletions.data} />}
    </Page>
  );
}

function PolicyForm({ policy, onSaved }: Readonly<{ policy: PolicyInput; onSaved: (policy: PolicyInput) => void }>) {
  const form = useAccountForm<PolicyInput>(policyForm, policy, async (values) => onSaved(await api<PolicyInput>('/platform/accounts/policy', { method: 'PUT', body: values })));
  const on = form.form.watch('deletionOn');
  const numbers = (name: 'minAge' | 'deletionDays', hint: string) => ({ ...form.form.register(name, { valueAsNumber: true }), type: 'number', error: !!form.errorOf(name), helperText: form.errorOf(name) ?? hint });
  // Switching off hides the waiting days: a wrong number there would stop the form without being seen.
  const toggle = (next: boolean, change: (value: boolean) => void) => {
    change(next);
    if (!next) void form.form.trigger('deletionDays').then((fine) => fine || form.form.resetField('deletionDays'));
  };
  return (
    <Card>
      <CardContent>
        <form onSubmit={form.onSubmit} noValidate>
          <Stack spacing={3}>
            <Typography variant="h6" component="h3">New accounts</Typography>
            <TextField label="Minimum age" {...numbers('minAge', '0 asks nobody. An organization can ask for more under its own sign-in security.')} />
            <Typography variant="h6" component="h3">Terms</Typography>
            <TextField label="Link to the terms" type="url" placeholder="https://" slotProps={{ inputLabel: { shrink: true } }} {...form.field('termsUrl')} />
            <TextField label="Link to the privacy policy" type="url" placeholder="https://" slotProps={{ inputLabel: { shrink: true } }} {...form.field('privacyUrl')} />
            <TextField label="Version" placeholder="2026-01" slotProps={{ inputLabel: { shrink: true } }} {...form.field('termsVersion', 'Change it when the text changes: everyone is asked again.')} />
            <Typography variant="h6" component="h3">Deleting an account</Typography>
            <Controller control={form.form.control} name="deletionOn" render={({ field }) => (
              <FormControlLabel control={<Switch checked={field.value} onChange={(event) => toggle(event.target.checked, field.onChange)} onBlur={field.onBlur} name={field.name} />} label="People can delete their own account" sx={{ minHeight: 44 }} />
            )} />
            {on && <TextField label="Waiting days" {...numbers('deletionDays', 'They can change their mind until then. We remind them 3 days before.')} />}
            <FormError>{form.problem}</FormError>
            <Stack direction="row"><Button type="submit" variant="contained" disabled={form.busy || !form.form.formState.isDirty}>{form.busy ? 'Saving…' : 'Save'}</Button></Stack>
          </Stack>
        </form>
      </CardContent>
    </Card>
  );
}

function Deletions({ list }: Readonly<{ list: DeletionList }>) {
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 1 }}>Requests to delete an account</Typography>
        {list.requests.length === 0 && <Typography variant="body2" color="text.secondary">None yet.</Typography>}
        <Stack component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {list.requests.map((request) => (
            <Box component="li" key={`${request.email}-${request.requestedAt}`} sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1.5, py: 1.5, borderTop: 1, borderColor: 'divider' }}>
              <Box sx={{ flex: '1 1 240px', minWidth: 0 }}>
                <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{request.email}</Typography>
                <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
                  Asked {formatDate(request.requestedAt)}, {request.settledAt ? `settled ${formatDate(request.settledAt)}` : `due ${formatDate(request.dueAt)}`}{request.reason && `. ${request.reason}`}{request.note && `. ${request.note}`}
                </Typography>
              </Box>
              <Chip size="small" variant="outlined" {...STATUS[request.status]} />
            </Box>
          ))}
        </Stack>
        {list.runs.length > 0 && (
          <Typography variant="body2" color="text.secondary" sx={{ mt: 2 }}>
            The job looks every hour. Last time it did something: {formatDateTime(list.runs[0]?.at ?? 0)}, {list.runs[0]?.deleted} deleted, {list.runs[0]?.reminded} reminded, {list.runs[0]?.blocked} held back, {list.runs[0]?.failed} failed.
          </Typography>
        )}
      </CardContent>
    </Card>
  );
}
