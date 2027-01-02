/** Writing a post once for several networks: its own words for each, a picture, hashtags, the AI, and when it goes out. */
import {
  ApiError, errorMessage, fileUrl, formatDateTime, formatValue, FormAutocomplete, FormDateTime, FormDialog, FormField, FormSelect, FormTags, FormText, ImageLibrary, listQuery, moduleApi, notifyWarning, useApi, usePortal,
  useSchemaForm, withQuery, type LibraryImage, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Chip from '@mui/material/Chip';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControl from '@mui/material/FormControl';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormHelperText from '@mui/material/FormHelperText';
import FormLabel from '@mui/material/FormLabel';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState, type ReactNode } from 'react';
import { list, str, type Page } from '../api.ts';
import { choices, Empty, FormRecord, Loading, localInput, Problem, useRun } from '../common.tsx';
import { addFile } from '../media/api.ts';
import { libraryPath, type Library as Videos } from '../reels/api.ts';
import { composeSchema } from '../schemas.ts';
import { AiLabel, NetworkSettings, settingsOf } from './PostSettings.tsx';
import { checkPosts, compose, editPost, mediaAddress, timesPath, writeCaptions, type Compose, type NetworkRule, type Planner, type PostRow } from './api.ts';
import { bulkText, FORMATS, formatOf, mediaOf, nextAt, places, shapeProblem, staysOut, stillNeeds, WEEKDAYS, withTags } from './rules.ts';

/** What the composer starts with: a post to change, or the first words of a new one. */
export type Start = { post?: PostRow; title?: string; text?: string; brief?: string; at?: string; media?: string; alt?: string; campaign?: string };

const row = { display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' } as const;
const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } } as const;

/** What the form opens with. */
function valuesOf({ post, title = '', text = '', brief = '', at = '', ...start }: Start, options: ReturnType<typeof places>) {
  const v = post?.values ?? {};
  const network = str(v.network);
  const place = options.find((o) => o.network === network && o.account === str(v.account)) ?? options.find((o) => o.network === network);
  return {
    title: post ? str(v.title) : title,
    text: text || str(v.text),
    brief,
    captions: {} as Record<string, string>,
    targets: place ? [place.key] : [],
    media: str(v.mediaUrl ?? start.media),
    more: str(v.mediaUrls),
    formats: (network ? { [network]: str(v.format) } : {}) as Record<string, string>,
    alt: str(v.altText ?? start.alt),
    collaborators: list(v.collaborators),
    comment: str(v.firstComment),
    link: str(v.link),
    campaign: str(v.campaign ?? start.campaign),
    labels: list(v.labels),
    action: post ? '' : 'draft',
    at: localInput(post ? str(v.scheduledAt) : at),
    settings: settingsOf(v),
  };
}
type Values = ReturnType<typeof valuesOf>;

/** The server names a network's field `x.format` or `x.text`; here they are `formats.x` and `captions.x`, and some are one for all. */
const ALL: Record<string, string> = {
  altText: 'alt', collaborators: 'collaborators',
  ...Object.fromEntries(Object.keys(settingsOf({})).map((key) => [key, `settings.${key}`])),
};
const here = (key: string) => key.replace(/^(\w+)\.(\w+)$/, (_, network: string, field: string) => ALL[field] ?? `${field === 'format' ? 'formats' : 'captions'}.${network}`);
function placed({ status, message, fields }: ApiError): never {
  throw new ApiError(status, message, Object.fromEntries(Object.entries(fields).map(([k, m]) => [here(k), m])));
}

export function Composer({ planner, start, onClose, onDone, onChecked }: Readonly<{ planner: Planner; start: Start; onClose: () => void; onDone: () => void; /** The posts have a new score. */ onChecked?: () => void }>) {
  const { org } = usePortal();
  const { post } = start;
  const options = places(planner);
  const direct = planner.manager || !planner.settings.approvalRequired;
  const form = useSchemaForm(composeSchema, {
    defaultValues: valuesOf(start, options),
    onSubmit: async ({ title, text, captions, formats, media, more, alt, collaborators, comment, link, campaign, labels, action, at, settings }) => {
      const own = (all: Record<string, string>) => Object.fromEntries(rules.flatMap((r) => (all[r.id]?.trim() ? [[r.id, all[r.id]!]] : [])));
      const body: Compose = {
        title, text, captions: own(captions), targets: picked.map(({ network, account }) => ({ network, account })), media_url: media,
        media_urls: mediaOf('', more), formats: own(formats), first_comment: comment, alt_text: alt, collaborators, link, campaign, labels, action, at: at ? new Date(at).toISOString() : '', settings,
      };
      const saved = post
        ? editPost(org.slug, post.id, body).then((r) => [r.post])
        : compose(org.slug, body).then((r) => r.posts);
      const posts = await saved.catch(placed);
      onDone();
      // Up to ten at once; the lists show the scores when they are there.
      if (!planner.settings.autoCheck || !text.trim()) return;
      void checkPosts(org.slug, posts.slice(0, 10).map((p) => p.id)).then((r) => {
        if (r.failed > 0) notifyWarning(bulkText(r, 'checked'));
        onChecked?.();
      }, (e: unknown) => notifyWarning(`The post was not checked: ${errorMessage(e)}`));
    },
  });
  const values = form.watch();
  const set = (name: 'text' | 'media' | 'more' | 'alt' | 'at', value: string) => form.setValue(name, value as never, { shouldDirty: true });
  const picked = options.filter((o) => values.targets.includes(o.key));
  const rules = planner.rules.filter((r) => picked.some((p) => p.network === r.id));
  const networks = rules.map((r) => r.id);

  return (
    <FormDialog
      title={post ? 'Change post' : 'New post'}
      description="Write it once. Each network takes the same text, or its own."
      submitLabel={post ? 'Save post' : 'Create post'}
      maxWidth="lg"
      onClose={onClose}
      form={form}
    >
      <FormText name="title" label="Title" hint="For your own list. YouTube shows it as the video title." />
      <FormField<string[]> name="targets">
        {({ value, onChange, error }) => (
          <FormControl component="fieldset" error={Boolean(error)}>
            <FormLabel component="legend">Where it goes</FormLabel>
            <Box sx={row}>
              {options.map(({ key, label }) => (
                // A post that is there already goes to one place.
                <FormControlLabel key={key} label={label} control={<Checkbox checked={value.includes(key)} onChange={(e) => onChange(e.target.checked ? [...(post ? [] : value), key] : value.filter((k) => k !== key))} />} />
              ))}
            </Box>
            {error && <FormHelperText>{error}</FormHelperText>}
          </FormControl>
        )}
      </FormField>
      <Writer
        networks={networks}
        brief={values.brief}
        onWritten={(captions) => {
          for (const [network, words] of Object.entries(captions)) form.setValue(`captions.${network}` as never, words as never, { shouldDirty: true });
          if (!form.getValues('text')) set('text', Object.values(captions)[0]!);
        }}
      />
      <FormText name="text" label="Text" multiline minRows={4} hint={`${[...values.text].length} characters`} />
      {planner.settings.hashtagGroups.length > 0 && (
        <Box sx={row} role="group" aria-label="Hashtag groups">
          <Typography variant="body2" color="text.secondary">Add hashtags:</Typography>
          {planner.settings.hashtagGroups.map((g) => <Button key={g.name} onClick={() => set('text', withTags(values.text, g.tags))}>{g.name}</Button>)}
        </Box>
      )}
      <Picture address={values.media} field={<FormText name="media" label="Image or video address" hint="A public address the network can read." />} onPicked={(address, shows) => { set('media', address); if (shows && !form.getValues('alt')) set('alt', shows); }} />
      <VideoPicker onPicked={(address) => set('media', address)} />
      {values.media && <FormText name="alt" label="What the picture shows" hint="Alt text, for people who do not see the picture." multiline />}
      <AiLabel networks={networks} />
      <MoreFields title={t('More pictures and videos')}>
        <Picture
          pick="Add one from the media library"
          address={values.more}
          field={<FormText name="more" label="More images and videos" multiline minRows={2} hint="One address a line. Several make a carousel where the network takes one." />}
          onPicked={(address) => set('more', address && [values.more.trimEnd(), address].filter(Boolean).join('\n'))}
        />
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormText name="comment" label="First comment" multiline hint="Written under the post once it is out, for example with a link or hashtags." />
          {picked.some((p) => p.network === 'instagram') && <FormTags name="collaborators" label="Made together with (Instagram)" hint="Up to 3 accounts, for example acme.cafe. They have to accept. A story has none." />}
          <Box sx={two}>
            <FormText name="link" label="Link" />
            <FormRecord name="campaign" module="campaigns" label="Campaign" none="No campaign" />
          </Box>
          <FormAutocomplete name="labels" label="Labels" multiple freeSolo options={planner.settings.labels.map((l) => ({ value: l, label: l }))} hint="Pick one, or type a new one and press Enter." />
          <NetworkSettings networks={networks} />
        </Stack>
      </MoreFields>
      {rules.length > 0 && (
        <Box component="section" aria-label="How it looks on each network" sx={two}>
          {rules.map((r) => <Preview key={r.id} rule={r} values={values} />)}
        </Box>
      )}
      <Box sx={two}>
        <FormSelect
          name="action"
          label="What happens next"
          none={post && 'Keep its status'}
          options={choices({ draft: 'Keep it as a draft', approval: 'Send it for approval', ...(direct ? { schedule: 'Schedule it', now: 'Publish it now' } : {}) })}
          hint={direct ? undefined : 'Posts need approval here.'}
          onChange={(next) => next === 'now' && set('at', '')}
        />
        {values.action !== 'now' && <FormDateTime name="at" label="Day and time" />}
      </Box>
      {values.action !== 'now' && <Times planner={planner} network={rules.length === 1 ? rules[0]!.id : ''} onPick={(at) => { set('at', localInput(at)); form.clearErrors('at'); }} />}
    </FormDialog>
  );
}

/** The AI writes a caption for each network that was picked. */
function Writer({ networks, brief, onWritten }: Readonly<{ networks: string[]; brief: string; onWritten: (captions: Record<string, string>) => void }>) {
  const { org } = usePortal();
  const [busy, run] = useRun();
  const write = () => run(async () => {
    const { captions } = await writeCaptions(org.slug, brief, networks);
    onWritten(Object.fromEntries(captions.map((c) => [c.network, withTags(c.text, c.hashtags)])));
  }, 'Captions are ready. Read them before they go out.');
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Stack spacing={1}>
        <FormText name="brief" label="What is the post about?" multiline hint="The AI writes a caption for every network you picked, in your own voice." />
        <div><Button variant="outlined" onClick={() => void write()} disabled={busy || networks.length === 0 || brief.trim() === ''}>{busy ? 'Writing…' : 'Write captions with AI'}</Button></div>
      </Stack>
    </Paper>
  );
}

/** The post as one network gets it, with room for that network's own words. */
function Preview({ rule, values }: Readonly<{ rule: NetworkRule; values: Values }>) {
  const words = values.captions[rule.id]?.trim() || values.text.trim();
  const media = mediaOf(values.media, values.more);
  const link = values.link.trim();
  const comment = values.comment.trim();
  const draft = { text: words, media, link, format: values.formats[rule.id] ?? '', comment };
  const needs = stillNeeds(rule, draft);
  const out = staysOut(rule, draft);
  const length = [...words].length;
  return (
    <Paper variant="outlined" sx={{ p: 2, minWidth: 0 }}>
      <Stack spacing={1.5}>
        <Box sx={row}>
          <Typography variant="h3" component="h3" sx={{ flexGrow: 1 }}>{rule.name}</Typography>
          <Typography variant="body2" color={length > rule.max ? 'error' : 'text.secondary'}>{formatValue(length, 'number')} of {formatValue(rule.max, 'number')}</Typography>
        </Box>
        {rule.formats.length > 1 && (
          <FormSelect
            name={`formats.${rule.id}`}
            label={`Format on ${rule.name}`}
            none={`By itself: ${FORMATS[formatOf(rule, { ...draft, format: '' })]}`}
            options={rule.formats.map((f) => ({ value: f, label: FORMATS[f]! }))}
          />
        )}
        {media.map((m, n) => <Shown key={m} address={m} check={(w, h) => shapeProblem(rule.id, formatOf(rule, draft), w, h)} name={media.length > 1 ? `Picture or video ${n + 1}` : undefined} />)}
        <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{words || 'Nothing written yet.'}</Typography>
        {link && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{link}</Typography>}
        {comment && !out.includes('the first comment') && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>First comment: {comment}</Typography>}
        {out.length > 0 && <Typography variant="body2" color="text.secondary">{rule.name} takes this without {out.join(' and ')}.</Typography>}
        {needs.length > 0 && <Typography variant="body2" color="error">Before it can go out: {needs.join(', ')}.</Typography>}
        <FormText name={`captions.${rule.id}`} label={`Own text for ${rule.name}`} hint="Empty takes the text above." multiline />
      </Stack>
    </Paper>
  );
}

/** A picture of this portal, or a link: pages may not load pictures from other sites. */
export function Shown({ address, name, check }: Readonly<{ address: string; name?: string; /** What does not fit about its shape, once it was loaded. */ check?: (width: number, height: number) => string | null }>) {
  const [size, setSize] = useState<[number, number] | null>(null);
  if (!address) return null;
  if (address.startsWith(`${window.location.origin}/`)) {
    const problem = size && check?.(...size);
    return (
      <>
        <Box
          component="img" src={address} alt={name ?? 'The post\'s picture'} sx={{ maxWidth: '100%', maxHeight: 240, objectFit: 'contain' }}
          onLoad={(e) => { const { naturalWidth: w, naturalHeight: h } = e.currentTarget as HTMLImageElement; setSize([w, h]); }}
        />
        {problem && <Typography variant="body2" color="error">{problem}</Typography>}
      </>
    );
  }
  return <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}><Link href={address} target="_blank" rel="noreferrer" variant="body2">{name ? `Open ${name.toLowerCase()}` : 'Open the picture or video'}</Link></Typography>;
}

/** The address of a picture, written, picked from the media library or uploaded into it. */
export function Picture({ address, field, pick = 'Pick from the media library', disabled, onPicked }: Readonly<{ address: string; field: ReactNode; pick?: string; disabled?: boolean; onPicked: (address: string, shows?: string) => void }>) {
  const { org } = usePortal();
  const [open, setOpen] = useState(false);
  const [busy, run] = useRun();
  const input = useRef<HTMLInputElement>(null);
  /** The file goes into the media library, which gives it an address others can open. */
  const upload = (file: File) => run(async () => onPicked((await mediaAddress(org.slug, (await addFile(org.slug, file, '')).id)).url));
  const use = (image: LibraryImage, shows: string) => run(async () => {
    onPicked((await mediaAddress(org.slug, image.id)).url, shows);
    setOpen(false);
  });
  return (
    <Stack spacing={1}>
      {field}
      <Box sx={row}>
        <Button disabled={disabled} onClick={() => setOpen(true)}>{pick}</Button>
        <Button disabled={disabled || busy} onClick={() => input.current!.click()}>{busy ? 'One moment…' : 'Upload a picture'}</Button>
        <input ref={input} type="file" accept="image/png,image/jpeg,image/webp,image/gif" hidden data-testid="picture-upload" onChange={(e) => { const [file] = [...e.target.files!]; e.target.value = ''; if (file) void upload(file); }} />
        {address && <Button disabled={disabled} onClick={() => onPicked('')}>{address.includes('\n') ? 'Take them all off' : 'Take it off'}</Button>}
      </Box>
      {open && (
        <Dialog open onClose={() => setOpen(false)} maxWidth="md" fullWidth aria-labelledby="library-title">
          <DialogTitle id="library-title">Media library</DialogTitle>
          <DialogContent dividers><Library onSelect={(image, shows) => void use(image, shows)} /></DialogContent>
          <DialogActions><Button onClick={() => setOpen(false)}>Close</Button></DialogActions>
        </Dialog>
      )}
    </Stack>
  );
}

/** A video of the Uploads library. It stays private to the team: the networks get an address of their own when the post goes out. */
function VideoPicker({ onPicked }: Readonly<{ onPicked: (address: string) => void }>) {
  const { org, session } = usePortal();
  const [open, setOpen] = useState(false);
  const uploads = session.apps.find((a) => a.id === 'uploads');
  const close = () => setOpen(false);
  return (
    <Box sx={row}>
      <Button onClick={() => setOpen(true)}>Pick a video from Uploads</Button>
      {uploads && <Button component="a" href={`${uploads.url}/o/${org.slug}`} target="_blank" rel="noreferrer">Upload a video</Button>}
      {open && (
        <Dialog open onClose={close} maxWidth="sm" fullWidth aria-labelledby="videos-title">
          <DialogTitle id="videos-title">Videos in Uploads</DialogTitle>
          <DialogContent dividers><VideoList onSelect={(address) => { onPicked(address); close(); }} /></DialogContent>
          <DialogActions><Button onClick={close}>Close</Button></DialogActions>
        </Dialog>
      )}
    </Box>
  );
}

function VideoList({ onSelect }: Readonly<{ onSelect: (address: string) => void }>) {
  const { org } = usePortal();
  const videos = useApi<Videos>(libraryPath(org.slug, 'video', '', 1));
  if (!videos.data) return videos.error ? <Problem error={videos.error} retry={videos.reload} /> : <Loading />;
  if (videos.data.items.length === 0) return <Empty>No videos yet. Upload one in the Uploads portal; it shows up here a moment later.</Empty>;
  return (
    <Stack spacing={1}>
      {videos.data.items.map(({ id, source }) => <Button key={id} variant="outlined" sx={{ justifyContent: 'flex-start', overflowWrap: 'anywhere' }} onClick={() => onSelect(source.url)}>{source.name}</Button>)}
    </Stack>
  );
}

function Library({ onSelect }: Readonly<{ onSelect: (image: LibraryImage, shows: string) => void }>) {
  const { org } = usePortal();
  const media = useApi<Page>(withQuery(moduleApi(org.slug, 'media'), listQuery({ pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  const images = (media.data?.items ?? []).flatMap<LibraryImage>((m) => {
    const file = m.values.file as unknown as { id: string; mime: string } | null;
    return file?.mime.startsWith('image/') ? [{ id: m.id, url: fileUrl(org.slug, file.id), name: str(m.values.name) }] : [];
  });
  return <ImageLibrary images={images} loading={media.loading} error={media.error?.message} onSelect={(image) => onSelect(image, str(media.data!.items.find((m) => m.id === image.id)!.values.altText))} />;
}

/** The next free posting times, and the times that worked best so far. */
function Times({ planner, network, onPick }: Readonly<{ planner: Planner; network: string; onPick: (at: string) => void }>) {
  const { org } = usePortal();
  const free = useApi<{ times: string[] }>(planner.settings.times.length > 0 ? timesPath(org.slug, network) : null);
  const times = free.data?.times ?? [];
  if (times.length === 0 && planner.best.length === 0) return null;
  return (
    <Stack spacing={1} role="group" aria-label="Times to pick">
      {times.length > 0 && (
        <Box sx={row}>
          <Typography variant="body2" color="text.secondary">Next free times:</Typography>
          {times.map((t) => <Chip key={t} label={formatDateTime(t)} onClick={() => onPick(t)} />)}
        </Box>
      )}
      {planner.best.length > 0 && (
        <Box sx={row}>
          <Typography variant="body2" color="text.secondary">Worked best so far:</Typography>
          {planner.best.map((b) => <Chip key={`${b.weekday} ${b.time}`} variant="outlined" label={`${WEEKDAYS[b.weekday - 1]} ${b.time}`} onClick={() => onPick(nextAt(b.weekday, b.time, planner.offset))} />)}
        </Box>
      )}
    </Stack>
  );
}
