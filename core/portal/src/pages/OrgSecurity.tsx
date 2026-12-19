import { Alert, Box, Button, Card, CardContent, Chip, MenuItem, Skeleton, Stack, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import { Controller } from 'react-hook-form';
import { useParams } from 'react-router-dom';
import type { OrgSecurityView } from '../../server/account/orgSecurity.ts';
import type { OrgSecurityInput, Rule } from '../../server/account/schemas.ts';
import { api, useApi } from '../api.ts';
import { useAuth } from '../auth.tsx';
import { BackLink } from '../components/account/BackLink.tsx';
import { ResetTwoFactorDialog } from '../components/account/ResetTwoFactorDialog.tsx';
import { useAccountForm } from '../components/account/useAccountForm.ts';
import { FormError } from '../components/login/fields.tsx';
import { CardGrid, Page } from '../components/Page.tsx';
import { formatDateTime } from '../dates.tsx';
import { orgSecurityForm } from '../forms/account.ts';

const RULE_WORDS: Record<Rule, string> = { off: 'Not required', any: 'Required: app or code by message', app: 'Required: authenticator app' };

/** What an organization asks of the accounts of its people. For its owners and admins, and super-admins. */
export function OrgSecurityPage({ back }: Readonly<{ back: string }>) {
  const { slug = '' } = useParams();
  const path = `/platform/orgs/${encodeURIComponent(slug)}/security`;
  const { data, error, reload, setData } = useApi<OrgSecurityView>(path);
  return (
    <Page title="Sign-in security" back={<BackLink to={`${back}/${slug}`}>{data?.org.name ?? 'Back'}</BackLink>} description="What everyone in this organization needs to sign in, and help for someone who lost their phone.">
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={360} />}
      {data && (
        <>
          <CardGrid columns="minmax(0, 2fr) minmax(0, 3fr)" sx={{ alignItems: 'start' }}>
            <RulesCard key={data.version} view={data} path={path} onSaved={setData} />
            <PeopleCard view={data} path={path} onSaved={setData} />
          </CardGrid>
          {data.log.length > 0 && <LogCard log={data.log} />}
        </>
      )}
    </Page>
  );
}

type CardProps = Readonly<{ view: OrgSecurityView; path: string; onSaved: (view: OrgSecurityView) => void }>;

function RulesCard({ view, path, onSaved }: CardProps) {
  const { twoFactor, minAge, version } = view;
  const form = useAccountForm<OrgSecurityInput>(orgSecurityForm, { twoFactor, minAge, version }, async (values) => onSaved(await api<OrgSecurityView>(path, { method: 'PUT', body: values })));
  const rule = form.form.watch('twoFactor');
  const without = view.people.filter((p) => !(rule === 'app' ? p.app : p.app || p.message)).length;
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 2 }}>Rules</Typography>
        <form onSubmit={form.onSubmit} noValidate>
          <Stack spacing={2.5}>
            <Controller control={form.form.control} name="twoFactor" render={({ field }) => (
              <TextField select label="Two-step sign-in" {...field} error={!!form.errorOf('twoFactor')} helperText={form.errorOf('twoFactor') ?? 'For everyone in this organization'}>
                {(Object.keys(RULE_WORDS) as Rule[]).map((id) => <MenuItem key={id} value={id}>{RULE_WORDS[id]}</MenuItem>)}
              </TextField>
            )} />
            {rule !== 'off' && rule !== twoFactor && without > 0 && (
              <Alert severity="warning">{without} of {view.people.length} {without === 1 ? 'has' : 'have'} not set this up. No portal opens for them until they do; they are asked when they sign in.</Alert>
            )}
            <TextField
              label="Minimum age to create an account" type="number" {...form.form.register('minAge', { valueAsNumber: true })} error={!!form.errorOf('minAge')}
              helperText={form.errorOf('minAge') ?? '0 asks nobody. People you invite enter their date of birth.'} slotProps={{ htmlInput: { min: 0, max: 120, inputMode: 'numeric' } }}
            />
            <FormError>{form.problem}</FormError>
            <Stack direction="row"><Button type="submit" variant="contained" disabled={form.busy || !form.form.formState.isDirty}>{form.busy ? 'Saving…' : 'Save'}</Button></Stack>
            {view.updatedAt && <Typography variant="caption" color="text.secondary">Last changed {formatDateTime(view.updatedAt)} by {view.updatedBy}</Typography>}
          </Stack>
        </form>
      </CardContent>
    </Card>
  );
}

function PeopleCard({ view, path, onSaved }: CardProps) {
  const { state } = useAuth();
  const me = state.status === 'signedIn' ? state.user.email : '';
  const [email, setEmail] = useState<string | null>(null);
  const on = view.people.filter((p) => p.app || p.message).length;
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3">People</Typography>
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>{on} of {view.people.length} use two-step sign-in.</Typography>
        <Stack component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {view.people.map((person) => (
            <Box component="li" key={person.email} sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1.25, py: 1.25, borderTop: 1, borderColor: 'divider' }}>
              <Box sx={{ flex: '1 1 200px', minWidth: 0 }}>
                <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{person.name || person.email}</Typography>
                {person.name && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{person.email}</Typography>}
              </Box>
              {person.app && <Chip size="small" color="success" variant="outlined" label="App" />}
              {person.message && <Chip size="small" color="success" variant="outlined" label="Message" />}
              {!person.app && !person.message && <Chip size="small" variant="outlined" label={person.account ? 'Off' : 'No account yet'} />}
              {(person.app || person.message) && person.email !== me && <Button variant="outlined" onClick={() => setEmail(person.email)} aria-label={`Reset two-step sign-in of ${person.email}`}>Reset</Button>}
            </Box>
          ))}
        </Stack>
      </CardContent>
      {email && <ResetTwoFactorDialog<OrgSecurityView> email={email} path={`${path}/reset`} onClose={() => setEmail(null)} onDone={(next) => { setEmail(null); onSaved(next); }} />}
    </Card>
  );
}

function LogCard({ log }: Readonly<{ log: OrgSecurityView['log'] }>) {
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 1 }}>Resets</Typography>
        <Stack component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {log.map((line) => (
            <Box component="li" key={`${line.email}-${line.at}`} sx={{ py: 1.25, borderTop: 1, borderColor: 'divider' }}>
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}><strong>{line.email}</strong> by {line.by}: {line.reason}</Typography>
              <Typography variant="caption" color="text.secondary">{formatDateTime(line.at)}</Typography>
            </Box>
          ))}
        </Stack>
      </CardContent>
    </Card>
  );
}
