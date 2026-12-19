/** The media library: pictures, papers and videos in folders, with a look at each and where it is used. */
import { SectionHeader, TreeEditor, uploadFile, useApi, useConfirm, useDebounced, useParam, usePortal, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Breadcrumbs from '@mui/material/Breadcrumbs';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import LinearProgress from '@mui/material/LinearProgress';
import MenuItem from '@mui/material/MenuItem';
import Pagination from '@mui/material/Pagination';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useRef, useState, type ReactNode } from 'react';
import { createRecord, str } from '../api.ts';
import { Empty, Loading, plural, Problem, useModule, useRun } from '../common.tsx';
import { join, libraryPath, moveFolder, removeFiles, removeFolder, type Folder, type Library, type MediaFile } from './api.ts';
import { FileDialog, FolderDialog, ImportDialog, MoveDialog } from './dialogs.tsx';
import { Look, MediaDrawer } from './MediaDrawer.tsx';

const TYPES = 'image/png,image/jpeg,image/webp,image/gif,application/pdf';
type Dialog = { kind: 'folder'; folder?: Folder; inside: string } | { kind: 'import' } | { kind: 'move'; ids: string[] } | { kind: 'edit'; file: PortalRecord };
type Filters = { q: string; kind: string; tag: string; everywhere: boolean };

export function Media({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [at, setAt] = useParam('folder');
  const [opened, setOpened] = useParam('file');
  const [filters, setFilters] = useState<Filters>({ q: '', kind: '', tag: '', everywhere: false });
  const [page, setPage] = useState(1);
  const [picked, setPicked] = useState<string[]>([]);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [uploading, setUploading] = useState<{ name: string; part: number } | null>(null);
  const [busy, run] = useRun();
  const input = useRef<HTMLInputElement>(null);
  const q = useDebounced(filters.q, 300);
  const folder = at ?? '';
  const library = useApi<Library>(libraryPath(org.slug, { ...filters, q, folder, page }));
  const l = library.data;

  const close = () => setDialog(null);
  const done = () => {
    close();
    setPicked([]);
    library.reload();
  };
  const go = (path: string) => {
    setAt(path || null);
    setPage(1);
    setPicked([]);
  };
  const narrow = (more: Partial<Filters>) => {
    setFilters({ ...filters, ...more });
    setPage(1);
  };

  const upload = async (files: File[]) => {
    for (const file of files) {
      setUploading({ name: file.name, part: 0 });
      await run(async () => {
        const value = await uploadFile(org.slug, file, { module: 'media', field: 'file' }, (part) => setUploading({ name: file.name, part }));
        const kind = value.mime === 'application/pdf' ? 'document' : 'photo';
        await createRecord(org.slug, 'media', { name: file.name.slice(0, 80), kind, file: value as never, folder: folder || null, tags: [] });
      }, `${file.name} is in the library.`);
    }
    setUploading(null);
    library.reload();
  };
  const remove = async (ids: string[], used: number) => {
    const files = plural(ids.length, 'file', 'files');
    const message = used > 0 ? `${plural(used, 'place still uses', 'places still use')} what you delete, and would show nothing there.` : 'Nothing uses what you delete. You can restore it from the bin.';
    if (await confirm({ title: `Delete ${files}?`, message, confirmLabel: 'Delete', destructive: true }) && await run(() => removeFiles(org.slug, ids), `${files} deleted.`)) {
      setOpened(null);
      done();
    }
  };
  const here = l?.folders.find((f) => f.path === folder);
  const dropFolder = async (f: Folder) => {
    const ok = await confirm({ title: `Remove the folder ${f.name}?`, message: 'What is in it goes one level up. No file is deleted.', confirmLabel: 'Remove folder', destructive: true });
    if (ok && await run(() => removeFolder(org.slug, f.path), 'Folder removed.')) {
      go(f.parent);
      library.reload();
    }
  };
  const putInto = (path: string, parent: string | null) => {
    const f = l!.folders.find((x) => x.path === path)!;
    const to = join(parent ?? '', f.name);
    void run(() => moveFolder(org.slug, path, to), 'Folder moved.').then((ok) => {
      if (ok && folder === path) go(to);
      library.reload();
    });
  };

  if (!l) return <Stack spacing={2}><SectionHeader title={title} />{library.error ? <Problem error={library.error} retry={at ? () => go('') : library.reload} /> : <Loading />}</Stack>;
  const narrowed = Boolean(q || filters.kind || filters.tag);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Pictures, papers and videos for banners, posts and campaigns."
        actions={(
          <>
            <Button variant="outlined" onClick={() => setDialog({ kind: 'import' })}>Import from the web</Button>
            <Button variant="contained" disabled={uploading !== null} onClick={() => input.current!.click()}>Upload</Button>
            <input ref={input} type="file" accept={TYPES} multiple hidden data-testid="media-upload" onChange={(e) => { const files = [...e.target.files!]; e.target.value = ''; void upload(files); }} />
          </>
        )}
      />
      {uploading && <Box><Typography variant="body2">Uploading {uploading.name}…</Typography><LinearProgress variant="determinate" value={uploading.part * 100} aria-label={`Uploading ${uploading.name}`} /></Box>}
      {library.error && <Problem error={library.error} retry={library.reload} />}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '280px 1fr' }, alignItems: 'start' }}>
        <Box component="nav" aria-label="Folders" sx={{ maxHeight: { xs: 300, md: '70vh' }, overflowY: 'auto', minWidth: 0 }}>
          <Button fullWidth variant={folder ? 'text' : 'outlined'} aria-pressed={!folder} onClick={() => go('')} sx={{ justifyContent: 'space-between', mb: 1 }}><span>Top of the library</span><span>{l.top}</span></Button>
          <TreeEditor
            nodes={l.folders.map((f) => ({ id: f.path, parentId: f.parent || null, title: f.name, badge: String(f.files) }))}
            selected={folder} onSelect={(n) => go(n.id)} onMove={putInto} onAdd={(inside) => setDialog({ kind: 'folder', inside: inside ?? '' })} empty="No folders yet."
          />
        </Box>
        <Stack spacing={2} sx={{ minWidth: 0 }}>
          <Crumbs folder={folder} go={go}>
            {here && <Button onClick={() => setDialog({ kind: 'folder', folder: here, inside: here.parent })}>Change folder</Button>}
            {here && <Button color="error" disabled={busy} onClick={() => void dropFolder(here)}>Remove folder</Button>}
          </Crumbs>
          <Narrow filters={filters} tags={l.tags} onChange={narrow} />
          {picked.length > 0 && (
            <Paper variant="outlined" role="group" aria-label="Picked files" sx={{ p: 1, display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography variant="body2" sx={{ flexGrow: 1 }}>{plural(picked.length, 'file', 'files')} picked</Typography>
              <Button onClick={() => setDialog({ kind: 'move', ids: picked })}>Move</Button>
              <Button color="error" disabled={busy} onClick={() => void remove(picked, l.files.reduce((n, f) => n + (picked.includes(f.id) ? f.used : 0), 0))}>Delete</Button>
              <Button color="inherit" onClick={() => setPicked([])}>Clear</Button>
            </Paper>
          )}
          {l.files.length === 0 && <Empty>{narrowed ? 'No file fits. Search in every folder, or with fewer filters.' : 'No files here yet. Upload some, or import one from the web.'}</Empty>}
          <Box component="ul" aria-label="Files" sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 160px), 1fr))' }}>
            {l.files.map((f) => (
              <FileCard key={f.id} file={f} folder={filters.everywhere ? str(f.values.folder) : ''} picked={picked.includes(f.id)} onOpen={() => setOpened(f.id)}
                onPick={(on) => setPicked(on ? [...picked, f.id] : picked.filter((id) => id !== f.id))} />
            ))}
          </Box>
          {l.total > l.pageSize && <Pagination count={Math.ceil(l.total / l.pageSize)} page={page} onChange={(_, p) => { setPage(p); setPicked([]); }} aria-label="Pages of files" />}
        </Stack>
      </Box>
      {dialog?.kind === 'folder' && <FolderDialog {...dialog} folders={l.folders} onClose={close} onDone={(path) => { close(); go(path); library.reload(); }} />}
      {dialog?.kind === 'import' && <ImportDialog folders={l.folders} folder={folder} tags={l.tags} onClose={close} onDone={done} />}
      {dialog?.kind === 'move' && <MoveDialog ids={dialog.ids} folders={l.folders} onClose={close} onDone={() => { setOpened(null); done(); }} />}
      {dialog?.kind === 'edit' && <FileDialog file={dialog.file} folders={l.folders} tags={l.tags} onClose={close} onDone={() => { setOpened(null); done(); }} />}
      {opened && !dialog && (
        <MediaDrawer id={opened} onClose={() => setOpened(null)} onEdit={(file) => setDialog({ kind: 'edit', file })} onMove={(id) => setDialog({ kind: 'move', ids: [id] })} onDelete={(id, used) => void remove([id], used)} />
      )}
    </Stack>
  );
}

function Crumbs({ folder, go, children }: Readonly<{ folder: string; go: (path: string) => void; children: ReactNode }>) {
  const names = folder ? folder.split('/') : [];
  return (
    <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
      <Breadcrumbs aria-label="Where you are" sx={{ flexGrow: 1 }}>
        {names.length === 0 ? <Typography sx={{ fontWeight: 600 }}>Library</Typography> : <Button onClick={() => go('')}>Library</Button>}
        {names.map((name, i) => {
          const path = names.slice(0, i + 1).join('/');
          return path === folder ? <Typography key={path} aria-current="page" sx={{ fontWeight: 600 }}>{name}</Typography> : <Button key={path} onClick={() => go(path)}>{name}</Button>;
        })}
      </Breadcrumbs>
      {children}
    </Stack>
  );
}

function Narrow({ filters: f, tags, onChange }: Readonly<{ filters: Filters; tags: string[]; onChange: (more: Partial<Filters>) => void }>) {
  const kinds = useModule('media').fields.find((x) => x.key === 'kind')!.options!;
  return (
    <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))', alignItems: 'center' }}>
      <TextField label="Search files" value={f.q} onChange={(e) => onChange({ q: e.target.value })} />
      <TextField select label="For" value={f.kind} onChange={(e) => onChange({ kind: e.target.value })} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
        <MenuItem value="">Everything</MenuItem>
        {kinds.map((k) => <MenuItem key={k.value} value={k.value}>{k.label}</MenuItem>)}
      </TextField>
      <TextField select label="Tag" value={f.tag} onChange={(e) => onChange({ tag: e.target.value })} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
        <MenuItem value="">Any tag</MenuItem>
        {tags.map((t) => <MenuItem key={t} value={t}>{t}</MenuItem>)}
      </TextField>
      <FormControlLabel control={<Switch checked={f.everywhere} onChange={(_, everywhere) => onChange({ everywhere })} />} label="In every folder" />
    </Box>
  );
}

function FileCard({ file, folder, picked, onPick, onOpen }: Readonly<{ file: MediaFile; folder: string; picked: boolean; onPick: (on: boolean) => void; onOpen: () => void }>) {
  const name = str(file.values.name);
  const video = file.values.kind === 'video';
  return (
    <Paper component="li" variant="outlined" sx={{ overflow: 'hidden', display: 'flex', flexDirection: 'column', borderColor: picked ? 'primary.main' : undefined }}>
      <ButtonBase onClick={onOpen} aria-label={`Open ${name}`} sx={{ height: 130, bgcolor: 'action.hover', overflow: 'hidden' }}>
        {video ? <Typography color="text.secondary">Video</Typography> : <Look file={file} height={130} />}
      </ButtonBase>
      <Stack direction="row" sx={{ alignItems: 'center', pr: 1 }}>
        <Checkbox checked={picked} onChange={(_, on) => onPick(on)} slotProps={{ input: { 'aria-label': `Pick ${name}` } }} />
        <Box sx={{ minWidth: 0, flexGrow: 1 }}>
          <Typography variant="body2" noWrap title={name}>{name}</Typography>
          <Typography variant="caption" color="text.secondary" noWrap component="div">{[folder, file.used > 0 ? `Used ${plural(file.used, 'time', 'times')}` : 'Not used'].filter(Boolean).join(' · ')}</Typography>
        </Box>
      </Stack>
    </Paper>
  );
}
