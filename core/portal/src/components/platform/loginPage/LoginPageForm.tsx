import {
  Box, Button, Card, CardContent, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, FormControlLabel, FormHelperText, Stack, Switch, TextField,
  Typography,
} from '@mui/material';
import { useState } from 'react';
import { Controller } from 'react-hook-form';
import { contrast, LOGIN_LOGO_MAX_BYTES, textOn, type LoginPageSettings } from '../../../../server/platform/loginPageRules.ts';
import type { LoginPageView } from '../../../../server/platform/loginPages.ts';
import { loginPageForm } from '../../../forms/loginPage.ts';
import { ImageField } from './ImageField.tsx';
import { LinkSection } from './LinkSection.tsx';
import { LoginPreview } from './LoginPreview.tsx';
import { PictureCard } from './PictureCard.tsx';
import { previewOf, toForm } from './previewOf.ts';
import { SetupActions } from './SetupActions.tsx';
import { SetupLayout } from './SetupLayout.tsx';
import { useSetupForm } from './useSetupForm.ts';

const LOGO = { maxBytes: LOGIN_LOGO_MAX_BYTES, maxSide: 600, keepAlpha: true };

/** From the top of the page down. React Hook Form puts the focus in the first wrong field by the order it met them, and would meet the controlled ones last. */
const PAGE_ORDER = ['slug', 'enabled', 'panelTitle', 'panelText', 'imageSide', 'imageAlt', 'heading', 'text', 'brandColor', 'support', 'showSignUp'] as const;

type Props = Readonly<{ view: LoginPageView; onView: (view: LoginPageView) => void }>;

/** Everything about an organization's page in one form with one Save, next to a live preview. */
export function LoginPageForm({ view, onView }: Props) {
  const setup = useSetupForm<LoginPageSettings, LoginPageView>({
    path: `/platform/orgs/${encodeURIComponent(view.org.slug)}/login-page`, view, onView, schema: loginPageForm, toForm,
    saved: (next) => (next.settings.enabled ? 'Saved. The login page is on.' : 'Saved. The login page is off.'),
  });
  const { values, images, imageErrors, setImage, busy, working } = setup;
  const { control, register, setValue, formState: { errors } } = setup.form;
  for (const name of PAGE_ORDER) register(name);
  const [confirm, setConfirm] = useState<'link' | 'reset' | null>(null);
  const saved = view.settings;

  const wanted = values.slug.trim().toLowerCase();
  const breaksLink = saved.enabled && saved.slug !== '' && wanted !== saved.slug;
  const preview = previewOf(view, values, images);
  const buttonText = textOn(preview.brandColor);

  const save = () => { setConfirm(null); void setup.save(); };
  const reset = () => void setup.reset('Back to the standard login page.').finally(() => setConfirm(null));

  return (
    <SetupLayout preview={<LoginPreview page={preview} />}>
      <form onSubmit={(event) => { event.preventDefault(); if (breaksLink) setConfirm('link'); else save(); }} noValidate aria-label="Login page settings">
        <Stack spacing={3}>
          <Card>
            <CardContent>
              <Typography variant="h6" component="h3" sx={{ mb: 2.5 }}>Link</Typography>
              <Stack spacing={2.5}>
                <Controller control={control} name="slug" render={({ field }) => <LinkSection
                  inputRef={field.ref} org={view.org.slug} base={view.linkBase} value={values.slug} error={errors.slug?.message} saved={{ slug: saved.slug, enabled: saved.enabled }}
                  onChange={(slug) => setValue('slug', slug, { shouldDirty: true, shouldValidate: true })}
                  onCreated={(slug) => {
                    setValue('enabled', true, { shouldDirty: true });
                    setValue('slug', slug, { shouldDirty: true, shouldValidate: true });
                    setup.setMessage(null);
                  }}
                />} />
                <Box>
                  <Controller control={control} name="enabled" render={({ field }) => (
                    <FormControlLabel control={<Switch checked={field.value} onChange={field.onChange} onBlur={field.onBlur} slotProps={{ input: { ref: field.ref } }} />} label="Use this login page" sx={{ minHeight: 44 }} />
                  )} />
                  <FormHelperText sx={{ mx: 0 }}>{values.enabled ? 'The link shows your page. The standard sign-in page keeps working too.' : 'Off: the link shows the standard sign-in page.'}</FormHelperText>
                </Box>
              </Stack>
            </CardContent>
          </Card>

          <PictureCard
            control={control} register={register} errors={errors} values={values} savedUrls={{ image: view.imageUrl, imageDark: view.imageDarkUrl }}
            images={images} imageErrors={imageErrors} setImage={setImage} placeholder={{ title: view.org.name, text: 'Everything our team works with, in one place.' }}
          />

          <Card>
            <CardContent>
              <Typography variant="h6" component="h3">Form</Typography>
              <Typography variant="body2" color="text.secondary" sx={{ mb: 3 }}>The logo, words and colour around the sign-in fields.</Typography>
              <Stack spacing={3}>
                <ImageField
                  label="Logo" hint={view.org.logoUrl ? 'Without one, the organization’s logo is used.' : 'Without one, the organization’s name is shown.'}
                  savedUrl={view.logoUrl} change={images.logo} rule={LOGO} error={imageErrors.logo} onChange={setImage('logo')}
                />
                <TextField
                  label="Heading" placeholder={`Sign in to ${view.org.name}`} {...register('heading')} error={!!errors.heading}
                  helperText={errors.heading?.message ?? `${values.heading.length} of 80`} slotProps={{ inputLabel: { shrink: true } }}
                />
                <TextField
                  label="Text" multiline minRows={2} maxRows={6} {...register('text')} error={!!errors.text}
                  helperText={errors.text?.message ?? `${values.text.length} of 300`} slotProps={{ inputLabel: { shrink: true } }}
                />
                <Controller control={control} name="brandColor" render={({ field: { ref, ...field } }) => (
                  <Stack direction="row" spacing={1.5} sx={{ alignItems: 'flex-start' }}>
                    <Box
                      component="input" type="color" aria-label="Pick the brand colour" value={preview.brandColor}
                      onChange={(event) => field.onChange((event.target as HTMLInputElement).value)}
                      sx={{ width: 48, height: 48, p: 0.5, border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: 'background.paper', cursor: 'pointer', flexShrink: 0 }}
                    />
                    <TextField
                      label="Brand colour" {...field} inputRef={ref} fullWidth error={!!errors.brandColor}
                      helperText={errors.brandColor?.message ?? `Button text is ${buttonText === '#ffffff' ? 'white' : 'black'}, so it stays readable (${contrast(preview.brandColor, buttonText).toFixed(1)}:1).`}
                    />
                  </Stack>
                )} />
                <TextField
                  label="Help contact" placeholder="help@example.com" {...register('support')} error={!!errors.support}
                  helperText={errors.support?.message ?? 'An email address or an https link, shown under the form. Terms and Privacy come from Branding in the Admin portal.'} slotProps={{ inputLabel: { shrink: true } }}
                />
                <Box>
                  <Controller control={control} name="showSignUp" render={({ field }) => (
                    <FormControlLabel control={<Switch checked={field.value} onChange={field.onChange} onBlur={field.onBlur} slotProps={{ input: { ref: field.ref } }} />} label="Show “Create an account”" sx={{ minHeight: 44 }} />
                  )} />
                  <FormHelperText sx={{ mx: 0 }}>For people you invited who have no account yet. Email and password sign-in is always shown.</FormHelperText>
                </Box>
              </Stack>
            </CardContent>
          </Card>

          <SetupActions setup={setup} onReset={view.version > 0 ? () => setConfirm('reset') : undefined} />
        </Stack>
      </form>

      <Dialog open={confirm !== null} onClose={() => !working && setConfirm(null)} fullWidth maxWidth="xs" aria-labelledby="login-page-confirm">
        <DialogTitle id="login-page-confirm">{confirm === 'reset' ? 'Reset the login page?' : 'Change the link?'}</DialogTitle>
        <DialogContent>
          <DialogContentText>
            {confirm === 'reset'
              ? `The pictures, logo, texts and colour are removed${saved.slug ? `, and /login/${saved.slug} shows the standard sign-in page` : ''}. This cannot be undone.`
              : `/login/${saved.slug} stops working and shows the standard sign-in page. ${wanted ? `Send people the new link: /login/${wanted}.` : ''}`}
          </DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setConfirm(null)} disabled={working}>Cancel</Button>
          {confirm === 'reset'
            ? <Button variant="contained" color="error" onClick={reset} disabled={busy}>{working ? 'Resetting…' : 'Reset'}</Button>
            : <Button variant="contained" onClick={save}>Save and change</Button>}
        </DialogActions>
      </Dialog>
    </SetupLayout>
  );
}
