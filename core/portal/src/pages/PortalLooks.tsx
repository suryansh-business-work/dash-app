import { Alert, Box, Button, Card, CardContent, FormControlLabel, MenuItem, Skeleton, Stack, Switch, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import { useParams, useSearchParams } from 'react-router-dom';
import { LOGIN_IMAGE_MAX_BYTES, type PortalLookSettings } from '../../server/platform/loginPageRules.ts';
import type { LoginPageView } from '../../server/platform/loginPages.ts';
import type { PortalLooksView, PortalLookView } from '../../server/platform/portalLooks.ts';
import { api, useApi } from '../api.ts';
import { BackLink } from '../components/account/BackLink.tsx';
import { Page } from '../components/Page.tsx';
import { ImageField } from '../components/platform/loginPage/ImageField.tsx';
import { LoginPreview } from '../components/platform/loginPage/LoginPreview.tsx';
import { previewOf, toForm } from '../components/platform/loginPage/previewOf.ts';
import { SetupActions } from '../components/platform/loginPage/SetupActions.tsx';
import { SetupLayout } from '../components/platform/loginPage/SetupLayout.tsx';
import { useSetupForm } from '../components/platform/loginPage/useSetupForm.ts';
import { portalLookForm } from '../forms/loginPage.ts';

const BACKGROUND = { maxBytes: LOGIN_IMAGE_MAX_BYTES, maxSide: 1920, keepAlpha: false };

/** What one portal's people see differently on the organization's login page. */
export function PortalLooksPage({ back }: Readonly<{ back: string }>) {
  const { slug = '' } = useParams();
  const [params, setParams] = useSearchParams();
  const base = `/platform/orgs/${encodeURIComponent(slug)}/login-page`;
  const page = useApi<LoginPageView>(base);
  const list = useApi<PortalLooksView>(`${base}/portals`);
  const portal = params.get('portal') ?? list.data?.portals[0]?.id ?? '';
  const look = useApi<PortalLookView>(portal ? `${base}/portals/${encodeURIComponent(portal)}` : null);
  const error = page.error ?? list.error ?? look.error;
  const ready = page.data && list.data && look.data?.portal.id === portal ? { page: page.data, list: list.data, look: look.data } : null;

  return (
    <Page width="wide" title="Login look for each portal" back={<BackLink to={`${back}/${slug}/login-page`}>Login page</BackLink>} description="People who come from one portal can see other words, another colour and another picture. What you leave empty comes from the login page.">
      {error && <Alert severity="error" action={<Button onClick={() => void Promise.all([page.reload(), list.reload(), look.reload()])}>Retry</Button>}>{error}</Alert>}
      {list.data && <FromPortals base={base} view={list.data} onView={list.setData} />}
      {list.data && (
        <TextField select label="Portal" value={portal} onChange={(event) => setParams({ portal: event.target.value })} sx={{ maxWidth: 360 }}>
          {list.data.portals.map((p) => <MenuItem key={p.id} value={p.id}>{p.name}{p.changed ? ' (own look)' : ''}</MenuItem>)}
        </TextField>
      )}
      {!ready && !error && <Skeleton variant="rounded" height={420} />}
      {ready && (
        <LookForm
          key={portal} base={base} page={ready.page} view={ready.look}
          onView={(next) => { look.setData(next); void list.reload(); }}
        />
      )}
    </Page>
  );
}

function FromPortals({ base, view, onView }: Readonly<{ base: string; view: PortalLooksView; onView: (view: PortalLooksView) => void }>) {
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const change = async (fromPortals: boolean) => {
    setBusy(true);
    setProblem(null);
    try {
      onView(await api<PortalLooksView>(`${base}/portals`, { method: 'PUT', body: { fromPortals } }));
    } catch (error) {
      setProblem(error instanceof Error ? error.message : 'This was not saved. Try again.');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card>
      <CardContent>
        <FormControlLabel
          sx={{ minHeight: 44 }} disabled={busy || (!view.pageOn && !view.fromPortals)}
          control={<Switch checked={view.fromPortals} onChange={(_, on) => void change(on)} />} label="Portals send people to our login page"
        />
        <Typography variant="body2" color="text.secondary">
          {view.pageOn ? 'Off: someone who opens a portal signed out sees the standard page. On: they see yours, with the look of that portal.' : 'Switch your login page on first.'}
        </Typography>
        {problem && <Alert severity="error" sx={{ mt: 2 }}>{problem}</Alert>}
      </CardContent>
    </Card>
  );
}

function LookForm({ base, page, view, onView }: Readonly<{ base: string; page: LoginPageView; view: PortalLookView; onView: (view: PortalLookView) => void }>) {
  const setup = useSetupForm<PortalLookSettings, PortalLookView>({ path: `${base}/portals/${view.portal.id}`, view, onView, schema: portalLookForm, saved: () => 'Saved.' });
  const { register, formState: { errors } } = setup.form;
  const { values, images, imageErrors, setImage } = setup;
  const standard = toForm(page.settings);
  const own = Object.fromEntries(Object.entries(values).filter(([, value]) => value !== ''));
  const picture = images.image === undefined ? view.imageUrl : images.image?.url ?? null;
  const preview = { ...previewOf(page, { ...standard, ...own }, {}), ...(picture ? { imageUrl: picture, imageDarkUrl: null } : {}) };
  const text = (name: keyof PortalLookSettings, label: string, fallback: string, lines = 1) => (
    <TextField
      label={label} placeholder={fallback} multiline={lines > 1} minRows={lines} {...register(name)} error={!!errors[name]} helperText={errors[name]?.message ?? ' '}
      slotProps={{ inputLabel: { shrink: true } }}
    />
  );
  return (
    <SetupLayout preview={<LoginPreview page={preview} />}>
      <form onSubmit={(event) => void setup.save(event)} noValidate>
        <Stack spacing={3}>
          <Card>
            <CardContent>
              <Typography variant="h6" component="h3" sx={{ mb: 2.5 }}>{view.portal.name}</Typography>
              <Stack spacing={1.5}>
                {text('heading', 'Heading', standard.heading || `Sign in to ${page.org.name}`)}
                {text('text', 'Text', standard.text, 2)}
                {text('panelTitle', 'Title on the picture', standard.panelTitle || page.org.name)}
                {text('panelText', 'Subtitle on the picture', standard.panelText, 2)}
                {text('brandColor', 'Colour', standard.brandColor)}
                <Box>
                  <ImageField
                    label="Picture" hint="PNG, JPEG or WebP. Used in light and dark mode. Without one, the login page's picture is shown."
                    savedUrl={view.imageUrl} change={images.image} rule={BACKGROUND} error={imageErrors.image} onChange={setImage('image')}
                  />
                </Box>
                {text('imageAlt', 'Picture description', 'Read out to people who cannot see it')}
              </Stack>
            </CardContent>
          </Card>
          <SetupActions setup={setup} onReset={view.version > 0 ? () => void setup.reset('This portal shows the login page as it is again.') : undefined} />
        </Stack>
      </form>
    </SetupLayout>
  );
}
