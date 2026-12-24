/** The partner's logo, photo, line and colour, kept once, and banners made from them in the browser, to download. */
import { Card, downloadBlob, errorMessage, Form, FormColor, FormField, FormSubmit, FormText, Loading, notifyError, notifySuccess, paletteOf, Problem, request, t, useApi, useSchemaForm, type FormFieldState } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import { useTheme } from '@mui/material/styles';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useId, useRef, useState } from 'react';
import type { BannerKit } from './api.ts';
import { draw, SIZES, type Picture } from './banner.ts';
import type { Sending } from './common.tsx';
import { bannerSchema } from './schemas.ts';

/** `file`: the one just sent, '' to take the picture away, left out while it stays. */
type Chosen = { url: string | null; file?: string };
type Send = Sending['send'];

/** The picture as a `data:` address: the security rules of the page allow no `blob:` one. */
const addressOf = (file: File) => new Promise<string>((done) => {
  const reader = new FileReader();
  reader.onload = () => done(reader.result as string);
  reader.readAsDataURL(file);
});
const valuesOf = (kit: BannerKit, accent: string) => ({ tagline: kit.tagline, colour: kit.colour || accent, logo: { url: kit.logo } as Chosen, photo: { url: kit.photo } as Chosen });

export function Banners({ path, send }: Readonly<{ path: string; send: Send }>) {
  const { data, error, reload } = useApi<BannerKit>(`${path}/banner`);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  return <Kit path={path} kept={data} send={send} />;
}

function Kit({ path, kept, send }: Readonly<{ path: string; kept: BannerKit; send: Send }>) {
  const { accent } = paletteOf(useTheme());
  const form = useSchemaForm(bannerSchema, {
    defaultValues: valuesOf(kept, accent),
    onSubmit: async (v) => {
      const saved = await request<BannerKit>(`${path}/banner`, { method: 'PUT', body: { tagline: v.tagline, colour: v.colour, logo: v.logo.file, photo: v.photo.file } });
      form.reset(valuesOf(saved, accent));
      notifySuccess(t('Saved.'));
    },
  });
  const now = form.watch();
  return (
    <Stack spacing={2}>
      <Card title={t('What your banners are made of')}>
        <Form form={form} label={t('What your banners are made of')}>
          <PickPicture name="logo" label={t('Logo')} maxMb={kept.maxMb} send={send} />
          <PickPicture name="photo" label={t('Photo')} maxMb={kept.maxMb} send={send} />
          <FormText name="tagline" label={t('A line about you')} hint={t('For example: Fresh bread every morning')} />
          <FormColor name="colour" label={t('Your colour')} hint={t('The words on it are black or white, whichever reads better.')} />
          <FormSubmit sx={{ alignSelf: 'flex-start' }} />
        </Form>
      </Card>
      <Preview name={kept.name} tagline={now.tagline.trim()} colour={now.colour} logo={now.logo.url} photo={now.photo.url} />
    </Stack>
  );
}

type PickProps = Readonly<{ name: string; label: string; maxMb: number; send: Send }>;
const PickPicture = ({ name, ...props }: PickProps) => <FormField<Chosen> name={name}>{(field) => <PictureInput {...props} field={field} />}</FormField>;

function PictureInput({ label, maxMb, send, field }: Omit<PickProps, 'name'> & { field: FormFieldState<Chosen> }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const help = useId();
  const add = async (file: File) => {
    setProblem('');
    if (file.size > maxMb * 1024 * 1024) return setProblem(t('Use a picture of at most {{n}} MB.', { n: String(maxMb) }));
    setBusy(true);
    await send(file).then(async (sent) => field.onChange({ file: sent.id, url: await addressOf(file) }), (e: unknown) => setProblem(errorMessage(e)));
    setBusy(false);
  };
  const wrong = problem || field.error;
  return (
    <Box>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        {field.value.url && <Box component="img" src={field.value.url} alt={label} sx={{ height: 56, maxWidth: 160, objectFit: 'contain', border: 1, borderColor: 'divider', borderRadius: 1 }} />}
        <Button component="label" variant="outlined" color="inherit" disabled={busy} sx={{ '&:focus-within': { outline: '2px solid', outlineOffset: 2 } }}>
          {busy ? t('Sending the file…') : label}
          <Box
            component="input" type="file" accept="image/png,image/jpeg,image/webp" ref={field.inputRef} aria-describedby={help} aria-invalid={Boolean(wrong)} disabled={busy}
            onChange={(e: React.ChangeEvent<HTMLInputElement>) => { const [file] = e.target.files!; if (file) void add(file); e.target.value = ''; }}
            sx={{ position: 'absolute', width: 1, height: 1, opacity: 0, cursor: 'pointer' }}
          />
        </Button>
        {field.value.url && <Button color="inherit" onClick={() => field.onChange({ file: '', url: null })}>{t('Take away: {{what}}', { what: label })}</Button>}
      </Stack>
      <FormHelperText id={help} error={Boolean(wrong)} role={wrong ? 'alert' : undefined}>{wrong || t('A PNG, JPEG or WebP picture of up to {{n}} MB', { n: String(maxMb) })}</FormHelperText>
    </Box>
  );
}

/** The picture at `url` once it is loaded. */
function usePicture(url: string | null): Picture | null {
  const [loaded, setLoaded] = useState<{ url: string; image: Picture } | null>(null);
  useEffect(() => {
    if (!url) return;
    const image = new Image();
    image.onload = () => setLoaded({ url, image });
    image.src = url;
  }, [url]);
  return loaded && loaded.url === url ? loaded.image : null;
}

function Preview({ name, tagline, colour, logo, photo }: Readonly<{ name: string; tagline: string; colour: string; logo: string | null; photo: string | null }>) {
  const [id, setId] = useState(SIZES[0]!.id);
  const size = SIZES.find((s) => s.id === id)!;
  const canvas = useRef<HTMLCanvasElement>(null);
  const [logoImage, photoImage] = [usePicture(logo), usePicture(photo)];
  useEffect(() => {
    const ctx = canvas.current!.getContext('2d');
    // While a colour is being typed the last banner stays.
    if (ctx && /^#[0-9a-f]{6}$/i.test(colour)) draw(ctx, size, { name, tagline, colour, logo: logoImage, photo: photoImage });
  }, [name, tagline, colour, size, logoImage, photoImage]);
  const save = () => canvas.current!.toBlob((blob) => {
    if (blob) downloadBlob(blob, `banner-${size.id}.png`);
    else notifyError(t('The banner could not be made. Try another picture.'));
  });
  return (
    <Card title={t('Your banner')}>
      <Stack spacing={2} sx={{ alignItems: 'flex-start' }}>
        <TextField select label={t('Size')} value={id} onChange={(e) => setId(e.target.value)} sx={{ minWidth: 240 }}>
          {SIZES.map((s) => <MenuItem key={s.id} value={s.id}>{t(s.label)} ({s.w} × {s.h})</MenuItem>)}
        </TextField>
        <Box component="canvas" key={size.id} ref={canvas} width={size.w} height={size.h} role="img" aria-label={t('Your banner: {{words}}', { words: [tagline, name].filter(Boolean).join(', ') })} sx={{ display: 'block', maxWidth: '100%', maxHeight: 480, border: 1, borderColor: 'divider' }} />
        <Button variant="contained" onClick={save}>{t('Download as PNG')}</Button>
        <Typography variant="body2" color="text.secondary">{t('The banner is made in your browser from what you see above, also before you save.')}</Typography>
      </Stack>
    </Card>
  );
}
