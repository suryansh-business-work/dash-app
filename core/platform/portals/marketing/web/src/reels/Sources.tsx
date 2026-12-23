/** Where a reel's media comes from: the Uploads library, stock photos and videos, an address on the web, or a picture made by AI. */
import { Form, FormSelect, FormSubmit, FormText, SectionHeader, useApi, useDebounced, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, Problem } from '../common.tsx';
import { libraryPath, makePicture, searchStock, sourceFromUrl, type Library, type Picture, type Source, type Stock } from './api.ts';
import { pictureSchema, stockSchema, urlSchema } from './schemas.ts';

type Add = Readonly<{ onAdd: (source: Source) => void }>;
const KINDS = [['', 'Everything'], ['video', 'Videos'], ['image', 'Pictures'], ['audio', 'Sound']] as const;

function Thumb({ source, label, onAdd }: Readonly<{ source: Source; label: string; onAdd: (s: Source) => void }>) {
  return (
    <Stack spacing={0.5} sx={{ width: 140 }}>
      <Box component="img" src={source.thumb || source.url} alt="" loading="lazy" sx={{ width: 140, height: 90, objectFit: 'cover', bgcolor: 'action.hover', borderRadius: 1 }} />
      <Typography variant="caption" noWrap title={label}>{label}</Typography>
      <Button size="small" onClick={() => onAdd(source)} aria-label={`Add ${label}`}>Add to reel</Button>
    </Stack>
  );
}

function FromLibrary({ onAdd }: Add) {
  const { org } = usePortal();
  const [kind, setKind] = useState('');
  const [q, setQ] = useState('');
  const [page, setPage] = useState(1);
  const words = useDebounced(q, 300);
  const files = useApi<Library>(libraryPath(org.slug, kind, words, page));
  const data = files.data;
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1}>
        <TextField size="small" label="Search your files" value={q} onChange={(e) => { setQ(e.target.value); setPage(1); }} />
        <TextField size="small" select label="Kind" value={kind} onChange={(e) => { setKind(e.target.value); setPage(1); }} sx={{ minWidth: 130 }}>
          {KINDS.map(([value, label]) => <MenuItem key={value || 'all'} value={value}>{label}</MenuItem>)}
        </TextField>
      </Stack>
      {files.error && !data && <Problem error={files.error} retry={files.reload} />}
      {files.loading && !data && <Loading />}
      {data?.told === false && data.items.length === 0 && <Empty>No files yet. Files you upload in Uploads show up here.</Empty>}
      {data && data.items.length === 0 && data.told && <Empty>No file fits that.</Empty>}
      {data && data.items.length > 0 && (
        <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 2 }}>
          {data.items.map((i) => <Thumb key={i.id} source={i.source} label={i.source.name} onAdd={onAdd} />)}
        </Box>
      )}
      {data && data.total > data.pageSize && (
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Button disabled={page <= 1} onClick={() => setPage(page - 1)}>Previous</Button>
          <Typography variant="caption">Page {data.page} of {Math.ceil(data.total / data.pageSize)}</Typography>
          <Button disabled={page * data.pageSize >= data.total} onClick={() => setPage(page + 1)}>Next</Button>
        </Stack>
      )}
    </Stack>
  );
}

function FromStock({ onAdd }: Add) {
  const { org } = usePortal();
  const [found, setFound] = useState<Stock | null>(null);
  const form = useSchemaForm(stockSchema, {
    defaultValues: { query: '', kind: 'photos' },
    onSubmit: async (v) => setFound(await searchStock(org.slug, v.query, v.kind)),
  });
  return (
    <Stack spacing={2}>
      <Form form={form} label="Stock media">
        <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
          <FormText name="query" label="Look for" />
          <FormSelect name="kind" label="Kind" options={[{ value: 'photos', label: 'Photos' }, { value: 'videos', label: 'Videos' }]} />
          <FormSubmit busyLabel="Looking…">Search</FormSubmit>
        </Stack>
      </Form>
      {found && found.items.length === 0 && <Empty>Nothing found for that.</Empty>}
      {found && found.items.length > 0 && (
        <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 2 }}>
          {found.items.map((i) => <Thumb key={i.link || i.source.url} source={i.source} label={i.title || i.source.name} onAdd={onAdd} />)}
        </Box>
      )}
    </Stack>
  );
}

function FromUrl({ onAdd }: Add) {
  const { org } = usePortal();
  const form = useSchemaForm(urlSchema, {
    defaultValues: { url: '', name: '' },
    onSubmit: async (v) => {
      onAdd((await sourceFromUrl(org.slug, v.url, v.name)).source);
      form.reset();
    },
  });
  return (
    <Form form={form} label="From an address">
      <FormText name="url" label="Address of the file" hint="A picture, video or sound that starts with https://" />
      <FormText name="name" label="Name" />
      <div><FormSubmit busyLabel="Checking…">Add to reel</FormSubmit></div>
    </Form>
  );
}

const SHAPES = [{ value: '', label: "The reel's shape" }, { value: 'square', label: 'Square' }, { value: 'portrait', label: 'Upright' }, { value: 'landscape', label: 'Wide' }];

function FromAi({ reelId, onAdd }: Add & Readonly<{ reelId: string }>) {
  const { org } = usePortal();
  const [made, setMade] = useState<Picture | null>(null);
  const form = useSchemaForm(pictureSchema, {
    defaultValues: { prompt: '', shape: '' },
    onSubmit: async (v) => setMade(await makePicture(org.slug, reelId, v.prompt, v.shape)),
  });
  return (
    <Stack spacing={2}>
      <Form form={form} label="Made by AI">
        <FormText name="prompt" label="What the picture shows" multiline minRows={2} />
        <FormSelect name="shape" label="Shape" options={SHAPES} />
        <div><FormSubmit busyLabel="Making the picture…">Make a picture</FormSubmit></div>
      </Form>
      {made && <Thumb source={made.source} label={made.source.name} onAdd={onAdd} />}
      {made?.revisedPrompt && <Typography variant="caption" color="text.secondary">Made from: {made.revisedPrompt}</Typography>}
    </Stack>
  );
}

export function Sources({ onAdd, reelId }: Add & Readonly<{ reelId: string }>) {
  return (
    <Stack spacing={3}>
      <SectionHeader title="Your files" level={2} />
      <FromLibrary onAdd={onAdd} />
      <SectionHeader title="Stock photos and videos" level={2} />
      <FromStock onAdd={onAdd} />
      <SectionHeader title="From an address" level={2} />
      <FromUrl onAdd={onAdd} />
      <SectionHeader title="A picture made by AI" level={2} />
      <Alert severity="info">The image service connected in Integrations makes it. It costs money.</Alert>
      <FromAi reelId={reelId} onAdd={onAdd} />
    </Stack>
  );
}
