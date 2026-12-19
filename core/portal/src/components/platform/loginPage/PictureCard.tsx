import { Card, CardContent, MenuItem, Stack, TextField, Typography } from '@mui/material';
import { Controller, type Control, type FieldErrors, type UseFormRegister } from 'react-hook-form';
import { LOGIN_IMAGE_MAX_BYTES, PANEL_TEXT_MAX, PANEL_TITLE_MAX, type StandardPageSettings } from '../../../../server/platform/loginPageRules.ts';
import { ImageField, type ImageChange } from './ImageField.tsx';
import type { ImageName } from './useSetupForm.ts';

const BACKGROUND = { maxBytes: LOGIN_IMAGE_MAX_BYTES, maxSide: 1920, keepAlpha: false };

type Props = Readonly<{
  /** Both forms have these fields, next to others of their own. */
  control: unknown; register: unknown; errors: unknown;
  values: StandardPageSettings;
  savedUrls: { image: string | null; imageDark: string | null };
  images: Partial<Record<ImageName, ImageChange>>;
  imageErrors: Partial<Record<ImageName, string | undefined>>;
  setImage: (name: ImageName) => (change: ImageChange) => void;
  /** What the panel shows while its fields are empty. */
  placeholder: { title: string; text: string };
}>;

/** The picture for light and dark mode, and the words on the frosted panel over it. */
export function PictureCard({ values, savedUrls, images, imageErrors, setImage, placeholder, ...form }: Props) {
  const control = form.control as Control<StandardPageSettings>;
  const register = form.register as UseFormRegister<StandardPageSettings>;
  const errors = form.errors as FieldErrors<StandardPageSettings>;
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3">Picture</Typography>
        <Typography variant="body2" color="text.secondary" sx={{ mb: 3 }}>Beside the form, or above it on phones, with your words on a frosted panel at its bottom.</Typography>
        <Stack spacing={3}>
          <ImageField
            label="Picture" hint="PNG, JPEG or WebP. Large pictures are made smaller before upload. Without one, a gradient is shown."
            savedUrl={savedUrls.image} change={images.image} rule={BACKGROUND} error={imageErrors.image} onChange={setImage('image')}
          />
          <ImageField
            label="Picture for dark mode" hint="Optional. Without one, dark mode shows the same picture."
            savedUrl={savedUrls.imageDark} change={images.imageDark} rule={BACKGROUND} error={imageErrors.imageDark} onChange={setImage('imageDark')}
          />
          <TextField
            label="Title on the picture" placeholder={placeholder.title} {...register('panelTitle')} error={!!errors.panelTitle} slotProps={{ inputLabel: { shrink: true } }}
            helperText={errors.panelTitle?.message ?? `${values.panelTitle.length} of ${PANEL_TITLE_MAX}`}
          />
          <TextField
            label="Subtitle on the picture" placeholder={placeholder.text} multiline minRows={2} maxRows={5} {...register('panelText')} error={!!errors.panelText}
            slotProps={{ inputLabel: { shrink: true } }} helperText={errors.panelText?.message ?? `${values.panelText.length} of ${PANEL_TEXT_MAX}`}
          />
          <Controller control={control} name="imageSide" render={({ field: { ref, ...field } }) => (
            <TextField select label="Picture position" {...field} inputRef={ref}>
              <MenuItem value="left">Left of the form</MenuItem>
              <MenuItem value="right">Right of the form</MenuItem>
              <MenuItem value="full">Behind the form</MenuItem>
            </TextField>
          )} />
          <TextField
            label="Picture description" {...register('imageAlt')} error={!!errors.imageAlt} slotProps={{ inputLabel: { shrink: true } }}
            helperText={errors.imageAlt?.message ?? 'Read out to people who cannot see it. Leave empty when it is only decoration.'}
          />
        </Stack>
      </CardContent>
    </Card>
  );
}
