import { Alert, Button, Checkbox, Dialog, DialogActions, DialogContent, DialogTitle, Divider, FormControlLabel, MenuItem, Stack, TextField, Typography } from '@mui/material';
import { useMemo, useState, type FormEvent } from 'react';
import { api, ApiError, useApi } from '../../api.ts';
import { monoFont } from '../../theme.ts';
import { AccessResultView } from './AccessResultView.tsx';
import { slugFromName, type AccessResult, type Catalog, type CatalogApp, type Org } from './shared.tsx';
import { SETUP_MIN_MS, WorkspaceSetup } from './WorkspaceSetup.tsx';
import { FormDrawer } from '../FormDrawer.tsx';

type Props = Readonly<{ open: boolean; onClose: () => void; onCreated: (org: Org) => void }>;
type Created = Org & { access?: AccessResult };

/** Apps shown first on the setup screen; the rest follow in catalog order. The super-admin is not an org app. */
const FEATURED = ['crm', 'marketing', 'communications', 'finance', 'hr', 'support'];

export function setupApps(apps: readonly CatalogApp[]): CatalogApp[] {
  const rank = (app: CatalogApp) => {
    const index = FEATURED.indexOf(app.id);
    return index === -1 ? FEATURED.length : index;
  };
  return apps.filter((app) => app.id !== 'superadmin').map((app, index) => ({ app, index }))
    .sort((a, b) => rank(a.app) - rank(b.app) || a.index - b.index).map(({ app }) => app);
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Name plus the address (slug), derived from the name until the person edits it, and (on by default) the
 * organization's owner or admin: they get an account and their login details by email.
 */
export function NewOrgDialog({ open, onClose, onCreated }: Props) {
  const [name, setName] = useState('');
  const [slug, setSlug] = useState('');
  const [slugEdited, setSlugEdited] = useState(false);
  const [withAdmin, setWithAdmin] = useState(true);
  const [adminName, setAdminName] = useState('');
  const [adminEmail, setAdminEmail] = useState('');
  const [adminRole, setAdminRole] = useState<'owner' | 'admin'>('owner');
  const [sendEmail, setSendEmail] = useState(true);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [created, setCreated] = useState<Created | null>(null);
  const { data: catalog } = useApi<Catalog>(open ? '/platform/catalog' : null);
  const apps = useMemo(() => setupApps(catalog?.apps ?? []), [catalog]);

  const reset = () => {
    setName('');
    setSlug('');
    setSlugEdited(false);
    setWithAdmin(true);
    setAdminName('');
    setAdminEmail('');
    setAdminRole('owner');
    setSendEmail(true);
    setErrors({});
    setFormError(null);
    setCreated(null);
  };

  const close = () => {
    if (busy) return;
    reset();
    onClose();
  };

  const finish = (org: Org) => {
    reset();
    onCreated(org);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setErrors({});
    setFormError(null);
    try {
      const body = withAdmin ? { name, slug, admin: { name: adminName, email: adminEmail, role: adminRole, sendEmail } } : { name, slug };
      // The setup screen shows while the server works, and for SETUP_MIN_MS at the least.
      const [org] = await Promise.all([api<Created>('/platform/orgs', { method: 'POST', body }), wait(SETUP_MIN_MS)]);
      if (org.access) setCreated(org);
      else finish(org);
    } catch (error) {
      if (error instanceof ApiError && Object.keys(error.fields).length > 0) setErrors(error.fields);
      else setFormError(error instanceof Error ? error.message : 'Could not create the organization');
    } finally {
      setBusy(false);
    }
  };

  if (created?.access) {
    return (
      <Dialog open={open} onClose={() => finish(created)} fullWidth maxWidth="sm" aria-labelledby="new-org-title">
        <DialogTitle id="new-org-title">{created.name} is ready</DialogTitle>
        <DialogContent><AccessResultView result={created.access} /></DialogContent>
        <DialogActions><Button variant="contained" onClick={() => finish(created)}>Open the organization</Button></DialogActions>
      </Dialog>
    );
  }

  const adminReady = !withAdmin || (adminName.trim() !== '' && adminEmail.trim() !== '');
  if (busy) return <WorkspaceSetup open={open} orgName={name} apps={apps} />;
  return (
    <FormDrawer
      title="New organization" open={open} onClose={close} onSubmit={(event) => void submit(event)}
      changed={[name, slug, adminName, adminEmail].some(Boolean)}
      actions={<Button type="submit" variant="contained" disabled={busy || !name.trim() || !slug || !adminReady}>{busy ? 'Creating…' : 'Create'}</Button>}
    >
      <Stack spacing={1.5} sx={{ pt: 0.5 }}>
        {formError && <Alert severity="error">{formError}</Alert>}
        <TextField
          label="Name" autoFocus required value={name} error={!!errors.name} helperText={errors.name}
          onChange={(event) => {
            setName(event.target.value);
            if (!slugEdited) setSlug(slugFromName(event.target.value));
          }}
        />
        <TextField
          label="Address" required value={slug} error={!!errors.slug}
          helperText={errors.slug ?? `Portals open it at <portal>.dashapp.cloud/o/${slug || 'address'}. Lowercase letters, digits and dashes.`}
          onChange={(event) => {
            setSlug(event.target.value.toLowerCase());
            setSlugEdited(true);
          }}
          slotProps={{ htmlInput: { spellCheck: false, autoComplete: 'off', maxLength: 40, style: { fontFamily: monoFont } } }}
        />
        <Divider />
        <FormControlLabel control={<Checkbox checked={withAdmin} onChange={(_, v) => setWithAdmin(v)} />} label="Add its owner or admin now" />
        {withAdmin && (
          <>
            <Typography variant="body2" color="text.secondary">They get an account with a temporary password and can open every portal of this organization and the DashApp app.</Typography>
            <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
              <TextField label="Their name" required fullWidth value={adminName} error={!!errors['admin.name']} helperText={errors['admin.name']} onChange={(e) => setAdminName(e.target.value)} />
              <TextField select label="Role" value={adminRole} onChange={(e) => setAdminRole(e.target.value as 'owner' | 'admin')} sx={{ minWidth: 140 }}>
                <MenuItem value="owner">Owner</MenuItem>
                <MenuItem value="admin">Admin</MenuItem>
              </TextField>
            </Stack>
            <TextField
              label="Their email" type="email" required value={adminEmail} error={!!errors['admin.email']} helperText={errors['admin.email']}
              onChange={(e) => setAdminEmail(e.target.value)} slotProps={{ htmlInput: { autoComplete: 'off', spellCheck: false } }}
            />
            <FormControlLabel control={<Checkbox checked={sendEmail} onChange={(_, v) => setSendEmail(v)} />} label="Email the login details" />
          </>
        )}
      </Stack>
    </FormDrawer>
  );
}
