import { Button, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, Stack } from '@mui/material';
import { useState } from 'react';
import { STANDARD_PANEL, type StandardPageSettings } from '../../../../server/platform/loginPageRules.ts';
import type { StandardPageView } from '../../../../server/platform/standardLoginPage.ts';
import { standardPageForm } from '../../../forms/loginPage.ts';
import { LoginPreview } from './LoginPreview.tsx';
import { PictureCard } from './PictureCard.tsx';
import { panelOf } from './previewOf.ts';
import { SetupActions } from './SetupActions.tsx';
import { SetupLayout } from './SetupLayout.tsx';
import { useSetupForm } from './useSetupForm.ts';

/** The picture and words of the standard sign-in page, next to a live preview. */
export function StandardPageForm({ view, onView }: Readonly<{ view: StandardPageView; onView: (view: StandardPageView) => void }>) {
  const setup = useSetupForm<StandardPageSettings, StandardPageView>({
    path: '/platform/login-page', view, onView, schema: standardPageForm, saved: () => 'Saved. Visitors see it within a minute.',
  });
  const { values, images, imageErrors, setImage, working } = setup;
  const { control, register, formState: { errors } } = setup.form;
  const [confirm, setConfirm] = useState(false);

  return (
    <SetupLayout preview={<LoginPreview page={null} standard={panelOf(view, values, images)} />}>
      <form onSubmit={(event) => void setup.save(event)} noValidate aria-label="Standard login page settings">
        <Stack spacing={3}>
          <PictureCard
            control={control} register={register} errors={errors} values={values} savedUrls={{ image: view.imageUrl, imageDark: view.imageDarkUrl }}
            images={images} imageErrors={imageErrors} setImage={setImage} placeholder={STANDARD_PANEL}
          />
          <SetupActions setup={setup} onReset={view.version > 0 ? () => setConfirm(true) : undefined} />
        </Stack>
      </form>
      <Dialog open={confirm} onClose={() => !working && setConfirm(false)} fullWidth maxWidth="xs" aria-labelledby="standard-page-confirm">
        <DialogTitle id="standard-page-confirm">Reset the standard login page?</DialogTitle>
        <DialogContent>
          <DialogContentText>The pictures and the words on them are removed, and the built-in look is shown. This cannot be undone.</DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setConfirm(false)} disabled={working}>Cancel</Button>
          <Button variant="contained" color="error" disabled={working} onClick={() => void setup.reset('Back to the built-in look.').finally(() => setConfirm(false))}>{working ? 'Resetting…' : 'Reset'}</Button>
        </DialogActions>
      </Dialog>
    </SetupLayout>
  );
}
