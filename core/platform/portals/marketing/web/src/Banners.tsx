/**
 * Studio: banners made from a size, a look, a headline, a button and pictures from the media library. The editor shows a
 * live preview, draws the finished banner to a PNG and keeps it in the banner's `image` file field, with the layout as
 * JSON in `design` so it can be opened and changed later.
 */
import {
  fileUrl, FormDialog, FormSelect, FormText, listQuery, moduleApi, SectionHeader, uploadFile, useApi, useParam, usePortal, useSchemaForm, withQuery,
  type FileValue, type PortalRecord,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { createRecord, deleteRecord, str, updateRecord, type Page } from './api.ts';
import { BannerDrawer } from './BannerDrawer.tsx';
import { choices, Empty, Loading, Problem, Status } from './common.tsx';
import { bannerSchema, SIZES } from './schemas.ts';

type Size = keyof typeof SIZES;
type Look = 'bold' | 'elegant' | 'night' | 'playful' | 'calm';

/** Colours and type for each look. */
export const LOOKS: Record<Look, { label: string; background: string; ink: string; button: string; buttonInk: string; font: string; weight: number }> = {
  bold: { label: 'Bold', background: '#1f3a93', ink: '#ffffff', button: '#ffd23f', buttonInk: '#1a1a1a', font: 'Inter, Arial, sans-serif', weight: 800 },
  elegant: { label: 'Elegant serif', background: '#f6f1ea', ink: '#2b2118', button: '#2b2118', buttonInk: '#f6f1ea', font: 'Georgia, serif', weight: 600 },
  night: { label: 'Night', background: '#10131a', ink: '#f2f4f8', button: '#7c5cff', buttonInk: '#ffffff', font: 'Inter, Arial, sans-serif', weight: 700 },
  playful: { label: 'Playful pastel', background: '#ffe3ec', ink: '#5b2a86', button: '#5b2a86', buttonInk: '#ffffff', font: 'Trebuchet MS, Arial, sans-serif', weight: 700 },
  calm: { label: 'Calm', background: '#e7f3ef', ink: '#1d4d43', button: '#1d4d43', buttonInk: '#ffffff', font: 'Inter, Arial, sans-serif', weight: 600 },
};

export type Layout = {
  width: number;
  height: number;
  pad: number;
  headline: { x: number; y: number; size: number; maxWidth: number };
  button: { x: number; y: number; w: number; h: number; size: number } | null;
  photo: { x: number; y: number; w: number; h: number } | null;
  logo: { x: number; y: number; size: number } | null;
};

/**
 * Where everything sits on a banner of this size, in its own pixels. The headline gets smaller as it gets longer so it
 * stays within about three lines; tall banners put the photo above the text, landscape ones to its right.
 */
export function layout(size: Size, headline: string, opts: { button: boolean; photo: boolean; logo: boolean }): Layout {
  const { width, height } = SIZES[size];
  const pad = Math.round(Math.min(width, height) * 0.07);
  const wide = width > height;
  const textWidth = wide && opts.photo ? Math.round(width * 0.55) - pad : width - pad * 2;
  const base = Math.round(Math.min(width, height) * (wide ? 0.11 : 0.09));
  const chars = Math.max(1, headline.trim().length);
  const perLine = textWidth / (base * 0.55);
  const lines = Math.ceil(chars / perLine);
  const fontSize = lines > 3 ? Math.max(Math.round(base * Math.sqrt(3 / lines)), Math.round(base * 0.5)) : base;
  const photo = opts.photo
    ? wide
      ? { x: Math.round(width * 0.55), y: 0, w: width - Math.round(width * 0.55), h: height }
      : { x: 0, y: 0, w: width, h: Math.round(height * 0.5) }
    : null;
  const textTop = photo && !wide ? photo.h + pad : pad + (opts.logo ? Math.round(base * 1.4) : 0);
  const buttonH = Math.round(base * 0.9);
  const button = opts.button ? { x: pad, y: height - pad - buttonH, w: Math.round(textWidth * 0.6), h: buttonH, size: Math.round(buttonH * 0.42) } : null;
  const logoSize = Math.round(base * 1.1);
  const logo = opts.logo ? { x: wide && photo ? pad : width - pad - logoSize, y: pad, size: logoSize } : null;
  return { width, height, pad, headline: { x: pad, y: textTop, size: fontSize, maxWidth: textWidth }, button, photo, logo };
}

/** Breaks a headline into lines that fit `maxWidth` using `measure`. */
export function wrap(text: string, maxWidth: number, measure: (s: string) => number): string[] {
  const lines: string[] = [];
  let line = '';
  for (const word of text.trim().split(/\s+/).filter(Boolean)) {
    const next = line ? `${line} ${word}` : word;
    if (line && measure(next) > maxWidth) {
      lines.push(line);
      line = word;
    } else line = next;
  }
  if (line) lines.push(line);
  return lines;
}

type Form = { name: string; size: Size; style: Look; headline: string; ctaText: string; background: string; photo: string; logo: string; status: string; campaign: string };
type Media = { id: string; name: string; kind: string; file: FileValue | null };

const blank: Form = { name: '', size: 'portrait', style: 'bold', headline: '', ctaText: '', background: '', photo: '', logo: '', status: 'draft', campaign: '' };

const fromRecord = (r: PortalRecord): Form => ({
  name: str(r.values.name),
  size: (str(r.values.size) in SIZES ? str(r.values.size) : 'portrait') as Size,
  style: (str(r.values.style) in LOOKS ? str(r.values.style) : 'bold') as Look,
  headline: str(r.values.headline),
  ctaText: str(r.values.ctaText),
  background: str(r.values.background),
  photo: str(r.values.photo),
  logo: str(r.values.logo),
  status: str(r.values.status) || 'draft',
  campaign: str(r.values.campaign),
});

const asFile = (v: unknown): FileValue | null =>
  v && typeof v === 'object' && typeof (v as FileValue).id === 'string' ? (v as FileValue) : null;

const isImage = (m: Media) => !!m.file && m.file.mime.startsWith('image/');

export function Banners({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const banners = useApi<Page>(withQuery(moduleApi(org.slug, 'banners'), listQuery({ pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  const mediaList = useApi<Page>(withQuery(moduleApi(org.slug, 'media'), listQuery({ pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  const media = useMemo<Media[]>(
    () => (mediaList.data?.items ?? []).map((m) => ({ id: m.id, name: str(m.values.name), kind: str(m.values.kind), file: asFile(m.values.file) })).filter(isImage),
    [mediaList.data],
  );
  const [opened, setOpened] = useParam('banner');
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [removing, setRemoving] = useState<PortalRecord | null>(null);

  const b = banners.data;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Make banners in the sizes each network wants, with pictures from the media library."
        actions={<Button variant="contained" onClick={() => setEditing('new')}>New banner</Button>}
      />
      {banners.loading && !b && <Loading />}
      {banners.error && !b && <Problem error={banners.error} retry={banners.reload} />}
      {b && b.items.length === 0 && <Empty>No banners yet. Press New banner to make the first one.</Empty>}
      {b && b.items.length > 0 && (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(220px, 1fr))' }}>
          {b.items.map((r) => {
            const image = asFile(r.values.image);
            const size = SIZES[str(r.values.size)] ?? SIZES.portrait;
            return (
              <Paper key={r.id} variant="outlined" sx={{ p: 1.5 }}>
                <Box sx={{ aspectRatio: `${size.width} / ${size.height}`, maxHeight: 260, mx: 'auto', bgcolor: 'action.hover', borderRadius: 1, overflow: 'hidden', mb: 1 }}>
                  {image ? <img src={fileUrl(org.slug, image.id)} alt={str(r.values.headline) || str(r.values.name)} style={{ width: '100%', height: '100%', objectFit: 'cover' }} /> : (
                    <Typography variant="caption" color="text.secondary" sx={{ display: 'block', p: 1 }}>No picture yet</Typography>
                  )}
                </Box>
                <Typography variant="subtitle2">{str(r.values.name)}</Typography>
                <Stack direction="row" spacing={1} sx={{ alignItems: 'center', mt: 0.5 }}>
                  <Status value={r.values.status} />
                  <Typography variant="caption" color="text.secondary">{size.label} {size.width}×{size.height}</Typography>
                </Stack>
                <Stack direction="row" sx={{ mt: 1, flexWrap: 'wrap' }}>
                  <Button size="small" aria-label={`Open ${str(r.values.name)}`} onClick={() => setOpened(r.id)}>Open</Button>
                  <Button size="small" onClick={() => setEditing(r)}>Edit</Button>
                  {image && <Button size="small" component="a" href={fileUrl(org.slug, image.id)} download={`${str(r.values.name) || 'banner'}.png`}>Download</Button>}
                  <Button size="small" color="error" onClick={() => setRemoving(r)}>Delete</Button>
                </Stack>
              </Paper>
            );
          })}
        </Box>
      )}
      {opened && !editing && <BannerDrawer id={opened} onClose={() => setOpened(null)} onEdit={setEditing} />}
      {editing && (
        <Editor
          banner={editing === 'new' ? null : editing}
          media={media}
          mediaProblem={mediaList.error}
          onClose={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            banners.reload();
          }}
        />
      )}
      {removing && (
        <FormDialog
          title={`Delete ${str(removing.values.name)}?`}
          description="The banner and its picture go to the bin, where it can be restored."
          submitLabel="Delete"
          busyLabel="Deleting…"
          danger
          onClose={() => setRemoving(null)}
          onSubmit={async () => {
            await deleteRecord(org.slug, 'banners', removing);
            setRemoving(null);
            banners.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
    </Stack>
  );
}

function Editor({ banner, media, mediaProblem, onClose, onSaved }: Readonly<{ banner: PortalRecord | null; media: Media[]; mediaProblem: Error | null; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const pick = (id: string | null) => media.find((m) => m.id === id);
  const url = (id: string | null) => {
    const file = pick(id)?.file;
    return file ? fileUrl(org.slug, file.id) : null;
  };
  const form = useSchemaForm(bannerSchema, {
    defaultValues: banner ? fromRecord(banner) : blank,
    onSubmit: async ({ status, campaign, name, ...look }) => {
      const png = await render(shown, { background: url(look.background), photo: url(look.photo), logo: url(look.logo) });
      const image = png ? await uploadFile(org.slug, new File([png], `${name}.png`, { type: 'image/png' }), { module: 'banners', field: 'image' }) : undefined;
      const values = { name, status, campaign, ...look, design: JSON.stringify({ version: 1, ...look, ctaText: look.ctaText ?? '' }), ...(image ? { image } : {}) };
      if (banner) await updateRecord(org.slug, 'banners', banner, values);
      else await createRecord(org.slug, 'banners', values);
      onSaved();
    },
  });
  const shown = form.watch();
  const pictures = (key: 'background' | 'photo' | 'logo', label: string) => (
    <FormSelect name={key} label={label} none="None" hint={key === 'photo' && media.length === 0 ? 'Add pictures in the media library first.' : undefined}
      options={[...(shown[key] && !pick(shown[key]) ? [{ value: shown[key], label: 'A picture no longer in the library' }] : []), ...media.map((m) => ({ value: m.id, label: m.name }))]} />
  );
  return (
    <FormDialog title={banner ? `Edit ${str(banner.values.name)}` : 'New banner'} submitLabel="Save banner" maxWidth="lg" onClose={onClose} form={form}>
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={3}>
        <Stack spacing={2} sx={{ flex: 1, minWidth: 260 }}>
          <FormText name="name" label="Name" required />
          <FormSelect name="size" label="Size" hint={SIZES[shown.size]!.hint} options={Object.entries(SIZES).map(([value, s]) => ({ value, label: `${s.label} ${s.width}×${s.height}` }))} />
          <FormSelect name="style" label="Look" options={Object.entries(LOOKS).map(([value, { label }]) => ({ value, label }))} />
          <FormText name="headline" label="Headline" hint={`${shown.headline.length}/60`} required />
          <FormText name="ctaText" label="Button text" hint="Optional, such as Book now" />
          {mediaProblem && <Typography variant="body2" color="error">Could not load the media library: {mediaProblem.message}</Typography>}
          {pictures('background', 'Background picture')}
          {pictures('photo', 'Photo')}
          {pictures('logo', 'Logo')}
          <FormSelect name="status" label="Status" options={choices({ draft: 'Draft', ready: 'Ready', posted: 'Posted' })} />
        </Stack>
        <Box sx={{ flex: 1, minWidth: 260 }}>
          <Typography variant="overline" color="text.secondary">Preview</Typography>
          <Preview form={shown} background={url(shown.background)} photo={url(shown.photo)} logo={url(shown.logo)} />
        </Box>
      </Stack>
    </FormDialog>
  );
}

/** The banner drawn with HTML at preview size, from the same layout the PNG uses. */
function Preview({ form, background, photo, logo }: Readonly<{ form: Form; background: string | null; photo: string | null; logo: string | null }>) {
  const look = LOOKS[form.style];
  const l = layout(form.size, form.headline, { button: !!form.ctaText.trim(), photo: !!photo, logo: !!logo });
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  return (
    <Box
      role="img"
      aria-label={`Banner preview: ${form.headline || 'no headline yet'}`}
      sx={{
        position: 'relative', width: '100%', maxWidth: l.width > l.height ? 520 : 360, aspectRatio: `${l.width} / ${l.height}`, overflow: 'hidden', borderRadius: 1,
        bgcolor: look.background, backgroundImage: background ? `url("${background}")` : undefined, backgroundSize: 'cover', backgroundPosition: 'center',
        containerType: 'inline-size', boxShadow: 1,
      }}
    >
      {l.photo && photo && (
        <Box component="img" src={photo} alt="" sx={{ position: 'absolute', left: pct(l.photo.x, l.width), top: pct(l.photo.y, l.height), width: pct(l.photo.w, l.width), height: pct(l.photo.h, l.height), objectFit: 'cover' }} />
      )}
      {l.logo && logo && (
        <Box component="img" src={logo} alt="" sx={{ position: 'absolute', left: pct(l.logo.x, l.width), top: pct(l.logo.y, l.height), width: pct(l.logo.size, l.width), aspectRatio: '1', objectFit: 'contain' }} />
      )}
      <Box sx={{ position: 'absolute', left: pct(l.headline.x, l.width), top: pct(l.headline.y, l.height), width: pct(l.headline.maxWidth, l.width), color: look.ink, fontFamily: look.font, fontWeight: look.weight, fontSize: `${(l.headline.size / l.width) * 100}cqw`, lineHeight: 1.15 }}>
        {form.headline || 'Your headline'}
      </Box>
      {l.button && (
        <Box sx={{ position: 'absolute', left: pct(l.button.x, l.width), top: pct(l.button.y, l.height), width: pct(l.button.w, l.width), height: pct(l.button.h, l.height), bgcolor: look.button, color: look.buttonInk, borderRadius: 99, display: 'flex', alignItems: 'center', justifyContent: 'center', fontFamily: look.font, fontWeight: 700, fontSize: `${(l.button.size / l.width) * 100}cqw` }}>
          {form.ctaText}
        </Box>
      )}
    </Box>
  );
}

const loadImage = (src: string | null): Promise<HTMLImageElement | null> =>
  new Promise((resolve) => {
    if (!src) return resolve(null);
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = src;
  });

const cover = (ctx: CanvasRenderingContext2D, img: HTMLImageElement, x: number, y: number, w: number, h: number) => {
  const scale = Math.max(w / img.width, h / img.height);
  const sw = w / scale;
  const sh = h / scale;
  ctx.drawImage(img, (img.width - sw) / 2, (img.height - sh) / 2, sw, sh, x, y, w, h);
};

/** Draws the banner at full size and answers the PNG, or null where the browser cannot draw (tests, very old browsers). */
async function render(form: Form, urls: { background: string | null; photo: string | null; logo: string | null }): Promise<Blob | null> {
  const canvas = document.createElement('canvas');
  let ctx: CanvasRenderingContext2D | null = null;
  try {
    ctx = canvas.getContext('2d');
  } catch {
    ctx = null;
  }
  if (!ctx) return null;
  const [background, photo, logo] = await Promise.all([loadImage(urls.background), loadImage(urls.photo), loadImage(urls.logo)]);
  const look = LOOKS[form.style];
  const l = layout(form.size, form.headline, { button: !!form.ctaText.trim(), photo: !!photo, logo: !!logo });
  canvas.width = l.width;
  canvas.height = l.height;
  ctx.fillStyle = look.background;
  ctx.fillRect(0, 0, l.width, l.height);
  if (background) cover(ctx, background, 0, 0, l.width, l.height);
  if (photo && l.photo) cover(ctx, photo, l.photo.x, l.photo.y, l.photo.w, l.photo.h);
  if (logo && l.logo) ctx.drawImage(logo, l.logo.x, l.logo.y, l.logo.size, l.logo.size);
  ctx.fillStyle = look.ink;
  ctx.textBaseline = 'top';
  ctx.font = `${look.weight} ${l.headline.size}px ${look.font}`;
  const c = ctx;
  wrap(form.headline, l.headline.maxWidth, (s) => c.measureText(s).width).forEach((line, i) => {
    c.fillText(line, l.headline.x, l.headline.y + i * l.headline.size * 1.15);
  });
  if (l.button) {
    ctx.fillStyle = look.button;
    ctx.beginPath();
    ctx.roundRect(l.button.x, l.button.y, l.button.w, l.button.h, l.button.h / 2);
    ctx.fill();
    ctx.fillStyle = look.buttonInk;
    ctx.font = `700 ${l.button.size}px ${look.font}`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(form.ctaText.trim(), l.button.x + l.button.w / 2, l.button.y + l.button.h / 2);
  }
  return new Promise((resolve) => canvas.toBlob((blob) => resolve(blob), 'image/png'));
}
