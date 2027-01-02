/**
 * Studio: banners made from a size, a look, a headline, a button and pictures from the media library. The editor shows a
 * live preview, draws the finished banner to a PNG and keeps it in the banner's `image` file field, with the layout as
 * JSON in `design` so it can be opened and changed later. A banner can carry up to three logos and a sticker, its text
 * sits at the top, in the middle or at the bottom, or every part is placed by hand; AI drafts the words and the look.
 */
import {
  fileUrl, FormDialog, FormSelect, FormSwitch, FormText, listQuery, moduleApi, SectionHeader, uploadFile, useApi, useParam, usePortal, useSchemaForm, withQuery,
  type FileValue, type PortalRecord, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Fragment, useMemo, useRef, useState } from 'react';
import { createRecord, deleteRecord, str, updateRecord, type Page } from './api.ts';
import { BannerDrawer } from './BannerDrawer.tsx';
import { choices, Empty, Loading, Problem, Status } from './common.tsx';
import { AiBanner, PART_NAMES, PlaceParts, type Free, type Part, type Suggested } from './BannerParts.tsx';
import { bannerSchema, SIZES } from './schemas.ts';

type Size = keyof typeof SIZES;
type Look = 'bold' | 'elegant' | 'night' | 'playful' | 'calm';
type TextAt = 'top' | 'middle' | 'bottom';
type At = { x: number; y: number };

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
  /** The first logo. */
  logo: { x: number; y: number; size: number } | null;
  /** The three places of the logos, empty where there is none. */
  logos: Array<{ x: number; y: number; size: number } | null>;
  sticker: { x: number; y: number; size: number } | null;
};

type Opts = { button: boolean; photo: boolean; logo: boolean; logo2?: boolean; logo3?: boolean; sticker?: boolean; textAt?: TextAt; free?: Free | null };

/**
 * Where everything sits on a banner of this size, in its own pixels. The headline gets smaller as it gets longer so it
 * stays within about three lines; tall banners put the photo above the text, landscape ones to its right.
 */
export function layout(size: Size, headline: string, opts: Opts): Layout {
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
  const present = [opts.logo, !!opts.logo2, !!opts.logo3];
  const textTop = photo && !wide ? photo.h + pad : pad + (present.some(Boolean) ? Math.round(base * 1.4) : 0);
  const buttonH = Math.round(base * 0.9);
  const button = opts.button ? { x: pad, y: height - pad - buttonH, w: Math.round(textWidth * 0.6), h: buttonH, size: Math.round(buttonH * 0.42) } : null;
  // Where the text sits: under the logos or the photo, in the middle, or just above the button.
  const block = lines * Math.round(fontSize * 1.15);
  const lowest = Math.max(textTop, height - pad - (button ? buttonH + pad : 0) - block);
  const middle = Math.min(lowest, Math.max(textTop, Math.round((height - block) / 2)));
  const textY = { top: textTop, middle, bottom: lowest }[opts.textAt ?? 'top'];
  const logoSize = Math.round(base * 1.1);
  const gap = Math.round(logoSize * 1.25);
  const logos = present.map((on, i) => (on ? { x: wide && photo ? pad + i * gap : width - pad - logoSize - i * gap, y: pad, size: logoSize } : null));
  const stickerSize = Math.round(Math.min(width, height) * 0.22);
  const sticker = opts.sticker ? { x: width - pad - stickerSize, y: height - pad - stickerSize, size: stickerSize } : null;
  // Parts placed by hand keep their size and move to where they were put.
  const put = <T extends At>(part: Part, at: T | null): T | null => {
    const free = opts.free?.[part];
    return at && free ? { ...at, x: Math.round((width * free.x) / 100), y: Math.round((height * free.y) / 100) } : at;
  };
  const placed = logos.map((l, i) => put(['logo', 'logo2', 'logo3'][i] as Part, l));
  return {
    width, height, pad, headline: put('headline', { x: pad, y: textY, size: fontSize, maxWidth: textWidth })!, button: put('button', button), photo,
    logo: placed[0] as Layout['logo'], logos: placed, sticker: put('sticker', sticker),
  };
}

/** Where every part of a layout is, in percent of the banner: the start of placing them by hand. */
export function toFree(l: Layout): Free {
  const pct = (p: At) => ({ x: Math.round((p.x / l.width) * 100), y: Math.round((p.y / l.height) * 100) });
  const free: Free = { headline: pct(l.headline) };
  if (l.button) free.button = pct(l.button);
  (['logo', 'logo2', 'logo3'] as const).forEach((part, i) => {
    const at = l.logos[i];
    if (at) free[part] = pct(at);
  });
  if (l.sticker) free.sticker = pct(l.sticker);
  return free;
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

type Form = {
  name: string; size: Size; style: Look; headline: string; ctaText: string; background: string; photo: string; logo: string; logo2: string; logo3: string; sticker: string;
  placement: 'auto' | 'free'; textAt: TextAt; status: string; campaign: string; everySize: boolean;
};
type Pics = { background: string | null; photo: string | null; logo: string | null; logo2: string | null; logo3: string | null; sticker: string | null };
type Media = { id: string; name: string; kind: string; file: FileValue | null };

const blank: Form = { name: '', size: 'portrait', style: 'bold', headline: '', ctaText: '', background: '', photo: '', logo: '', logo2: '', logo3: '', sticker: '', placement: 'auto', textAt: 'top', status: 'draft', campaign: '', everySize: false };

const fromRecord = (r: PortalRecord): Form => ({
  name: str(r.values.name),
  size: (str(r.values.size) in SIZES ? str(r.values.size) : 'portrait') as Size,
  style: (str(r.values.style) in LOOKS ? str(r.values.style) : 'bold') as Look,
  headline: str(r.values.headline),
  ctaText: str(r.values.ctaText),
  background: str(r.values.background),
  photo: str(r.values.photo),
  logo: str(r.values.logo),
  logo2: str(r.values.logo2),
  logo3: str(r.values.logo3),
  sticker: str(r.values.sticker),
  placement: str(r.values.placement) === 'free' ? 'free' : 'auto',
  textAt: (['top', 'middle', 'bottom'].includes(str(r.values.textAt)) ? str(r.values.textAt) : 'top') as TextAt,
  status: str(r.values.status) || 'draft',
  campaign: str(r.values.campaign),
  everySize: false,
});

/** A new banner that starts as another one looks. */
const copyOf = (r: PortalRecord): Form => ({ ...fromRecord(r), name: `${str(r.values.name)} copy`.slice(0, 80), status: 'draft' });

/** Where the parts were put by hand, from the layout kept with the banner. */
const freeOf = (r: PortalRecord): Free => {
  try {
    return (JSON.parse(str(r.values.design)) as { free?: Free }).free ?? {};
  } catch {
    return {};
  }
};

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
  const [editing, setEditing] = useState<PortalRecord | 'new' | { copy: PortalRecord } | null>(null);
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
                  <Button size="small" onClick={() => setEditing({ copy: r })}>Copy</Button>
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
          banner={editing === 'new' || 'copy' in editing ? null : editing}
          from={editing !== 'new' && 'copy' in editing ? editing.copy : null}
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

function Editor({ banner, from, media, mediaProblem, onClose, onSaved }: Readonly<{ banner: PortalRecord | null; from: PortalRecord | null; media: Media[]; mediaProblem: Error | null; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const [placed, setPlaced] = useState<Free>(() => {
    const start = banner ?? from;
    return start ? freeOf(start) : {};
  });
  // The sizes already saved, so pressing Save again after a failure makes none of them twice.
  const done = useRef(new Set<string>());
  const pick = (id: string | null) => media.find((m) => m.id === id);
  const url = (id: string | null) => {
    const file = pick(id)?.file;
    return file ? fileUrl(org.slug, file.id) : null;
  };
  const picturesOf = (f: Form): Pics => ({ background: url(f.background), photo: url(f.photo), logo: url(f.logo), logo2: url(f.logo2), logo3: url(f.logo3), sticker: url(f.sticker) });
  const form = useSchemaForm(bannerSchema, {
    defaultValues: banner ? fromRecord(banner) : from ? copyOf(from) : blank,
    onSubmit: async ({ status, campaign, name, everySize, ...look }) => {
      const free = look.placement === 'free' ? hand : undefined;
      // The chosen size first, under the name as typed; the others carry their size in the name.
      const sizes = everySize ? [look.size, ...Object.keys(SIZES).filter((s) => s !== look.size)] : [look.size];
      for (const size of sizes.filter((s) => !done.current.has(s))) {
        const called = size === look.size ? name : `${name.slice(0, 66)} · ${SIZES[size]!.label}`;
        const png = await render({ ...shown, size: size as Size }, picturesOf(shown), free);
        const image = png ? await uploadFile(org.slug, new File([png], `${called}.png`, { type: 'image/png' }), { module: 'banners', field: 'image' }) : undefined;
        const its = { ...look, size };
        const values = { name: called, status, campaign, ...its, design: JSON.stringify({ version: 1, ...its, ctaText: look.ctaText ?? '', free }), ...(image ? { image } : {}) };
        if (banner && size === look.size) await updateRecord(org.slug, 'banners', banner, values);
        else await createRecord(org.slug, 'banners', values);
        done.current.add(size);
      }
      onSaved();
    },
  });
  const shown = form.watch();
  const pics = picturesOf(shown);
  // Every part that is on the banner, each starting where the automatic layout puts it.
  const auto = toFree(layout(shown.size, shown.headline, { ...shownOpts(shown, pics), textAt: shown.textAt }));
  const hand: Free = { ...auto, ...placed };
  const free = shown.placement === 'free' ? hand : null;
  const parts = (Object.keys(PART_NAMES) as Part[]).filter((p) => p in auto);
  const suggested = (s: Suggested) => {
    const set = (name: 'size' | 'style' | 'headline' | 'ctaText' | 'textAt', value: string) => form.setValue(name, value as never, { shouldDirty: true, shouldValidate: true });
    if (s.size in SIZES) set('size', s.size);
    if (s.style in LOOKS) set('style', s.style);
    set('headline', s.headline);
    set('ctaText', s.ctaText);
    set('textAt', s.textAt);
  };
  const pictures = (key: 'background' | 'photo' | 'logo' | 'logo2' | 'logo3' | 'sticker', label: string) => (
    <FormSelect name={key} label={label} none="None" hint={key === 'photo' && media.length === 0 ? 'Add pictures in the media library first.' : undefined}
      options={[...(shown[key] && !pick(shown[key]) ? [{ value: shown[key], label: 'A picture no longer in the library' }] : []), ...media.map((m) => ({ value: m.id, label: m.name }))]} />
  );
  return (
    <FormDialog title={banner ? `Edit ${str(banner.values.name)}` : 'New banner'} submitLabel="Save banner" maxWidth="lg" onClose={onClose} form={form}>
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={3}>
        <Stack spacing={2} sx={{ flex: 1, minWidth: 260 }}>
          <FormText name="name" label="Name" required />
          <AiBanner size={shown.size} onSuggest={suggested} />
          <FormSelect name="size" label="Size" hint={SIZES[shown.size]!.hint} options={Object.entries(SIZES).map(([value, s]) => ({ value, label: `${s.label} ${s.width}×${s.height}` }))} />
          {!banner && <FormSwitch name="everySize" label="Also make the other sizes" />}
          <FormSelect name="style" label="Look" options={Object.entries(LOOKS).map(([value, { label }]) => ({ value, label }))} />
          <FormText name="headline" label="Headline" hint={`${shown.headline.length}/60`} required />
          {mediaProblem && <Typography variant="body2" color="error">Could not load the media library: {mediaProblem.message}</Typography>}
          <MoreFields title={t('Pictures')}>
            <Stack spacing={2.5}>
              {pictures('background', 'Background picture')}
              {pictures('photo', 'Photo')}
              {pictures('logo', 'Logo')}
              {pictures('logo2', 'Second logo')}
              {pictures('logo3', 'Third logo')}
              {pictures('sticker', 'Sticker')}
            </Stack>
          </MoreFields>
          <MoreFields title={t('Button and layout')}>
            <Stack spacing={2.5}>
              <FormText name="ctaText" label="Button text" hint="Optional, such as Book now" />
              <FormSelect name="placement" label="Layout" options={choices({ auto: 'Automatic', free: 'Free: place each part' })} />
              {shown.placement === 'auto' && <FormSelect name="textAt" label="Text sits" options={choices({ top: 'At the top', middle: 'In the middle', bottom: 'At the bottom' })} />}
              {free && <PlaceParts parts={parts} free={free} onMove={(part, axis, value) => setPlaced({ ...hand, [part]: { ...hand[part]!, [axis]: value } })} />}
              <FormSelect name="status" label="Status" options={choices({ draft: 'Draft', ready: 'Ready', posted: 'Posted' })} />
            </Stack>
          </MoreFields>
        </Stack>
        <Box sx={{ flex: 1, minWidth: 260 }}>
          <Typography variant="overline" color="text.secondary">Preview</Typography>
          <Preview form={shown} pics={pics} free={free} />
        </Box>
      </Stack>
    </FormDialog>
  );
}

/** What is on the banner, for the layout. */
const shownOpts = (form: Form, pics: Pics): Opts => ({ button: !!form.ctaText.trim(), photo: !!pics.photo, logo: !!pics.logo, logo2: !!pics.logo2, logo3: !!pics.logo3, sticker: !!pics.sticker });

/** The banner drawn with HTML at preview size, from the same layout the PNG uses. */
function Preview({ form, pics, free }: Readonly<{ form: Form; pics: Pics; free: Free | null }>) {
  const look = LOOKS[form.style];
  const l = layout(form.size, form.headline, { ...shownOpts(form, pics), textAt: form.textAt, free });
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  const at = (p: At) => ({ position: 'absolute', left: pct(p.x, l.width), top: pct(p.y, l.height) }) as const;
  const square = (s: { x: number; y: number; size: number }, src: string) => (
    <Box component="img" src={src} alt="" sx={{ ...at(s), width: pct(s.size, l.width), aspectRatio: '1', objectFit: 'contain' }} />
  );
  return (
    <Box
      role="img"
      aria-label={`Banner preview: ${form.headline || 'no headline yet'}`}
      sx={{
        position: 'relative', width: '100%', maxWidth: l.width > l.height ? 520 : 360, aspectRatio: `${l.width} / ${l.height}`, overflow: 'hidden', borderRadius: 1,
        bgcolor: look.background, backgroundImage: pics.background ? `url("${pics.background}")` : undefined, backgroundSize: 'cover', backgroundPosition: 'center',
        containerType: 'inline-size', boxShadow: 1,
      }}
    >
      {l.photo && pics.photo && (
        <Box component="img" src={pics.photo} alt="" sx={{ ...at(l.photo), width: pct(l.photo.w, l.width), height: pct(l.photo.h, l.height), objectFit: 'cover' }} />
      )}
      {LOGO_KEYS.map((key, i) => {
        const where = l.logos[i];
        return where ? <Fragment key={key}>{square(where, pics[key]!)}</Fragment> : null;
      })}
      <Box sx={{ ...at(l.headline), width: pct(l.headline.maxWidth, l.width), color: look.ink, fontFamily: look.font, fontWeight: look.weight, fontSize: `${(l.headline.size / l.width) * 100}cqw`, lineHeight: 1.15 }}>
        {form.headline || 'Your headline'}
      </Box>
      {l.button && (
        <Box sx={{ ...at(l.button), width: pct(l.button.w, l.width), height: pct(l.button.h, l.height), bgcolor: look.button, color: look.buttonInk, borderRadius: 99, display: 'flex', alignItems: 'center', justifyContent: 'center', fontFamily: look.font, fontWeight: 700, fontSize: `${(l.button.size / l.width) * 100}cqw` }}>
          {form.ctaText}
        </Box>
      )}
      {l.sticker && pics.sticker && square(l.sticker, pics.sticker)}
    </Box>
  );
}

const LOGO_KEYS = ['logo', 'logo2', 'logo3'] as const;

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
async function render(form: Form, urls: Pics, free: Free | undefined): Promise<Blob | null> {
  const canvas = document.createElement('canvas');
  let ctx: CanvasRenderingContext2D | null = null;
  try {
    ctx = canvas.getContext('2d');
  } catch {
    ctx = null;
  }
  if (!ctx) return null;
  const [background, photo, logo, logo2, logo3, sticker] = await Promise.all([urls.background, urls.photo, urls.logo, urls.logo2, urls.logo3, urls.sticker].map(loadImage));
  const look = LOOKS[form.style];
  // A picture that did not load is not on the banner.
  const l = layout(form.size, form.headline, { button: !!form.ctaText.trim(), photo: !!photo, logo: !!logo, logo2: !!logo2, logo3: !!logo3, sticker: !!sticker, textAt: form.textAt, free: free ?? null });
  canvas.width = l.width;
  canvas.height = l.height;
  ctx.fillStyle = look.background;
  ctx.fillRect(0, 0, l.width, l.height);
  if (background) cover(ctx, background, 0, 0, l.width, l.height);
  if (photo && l.photo) cover(ctx, photo, l.photo.x, l.photo.y, l.photo.w, l.photo.h);
  for (const [img, at] of [[logo, l.logos[0]], [logo2, l.logos[1]], [logo3, l.logos[2]], [sticker, l.sticker]] as const) {
    if (img && at) ctx.drawImage(img, at.x, at.y, at.size, at.size);
  }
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
