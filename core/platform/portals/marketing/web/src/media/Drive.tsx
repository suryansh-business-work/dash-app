/** The organization's Google Drive beside the media library: browse it, take files in, share them, and see its space. */
import { canManage, fileSize, FormDialog, FormSelect, FormSwitch, FormText, formatDateTime, formatValue, SectionHeader, StatusChip, UrlTabs, useApi, useConfirm, usePortal, useSchemaForm, useWatch } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, plural, Problem, useRun } from '../common.tsx';
import {
  ACCESS, count, drivesPath, filesPath, KINDS, permissionsPath, ROLES, share, shareSchema, statusPath, take, takes, takeSchema, unshare, WHO,
  type Browse as Ask, type Count, type DriveFile, type Listing, type Permission, type Status, type Took,
} from './driveApi.ts';

export function Drive({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="The organization's Google Drive, connected in the Integrations portal: find files, take pictures and PDFs into the media library, and share them." />
      <UrlTabs
        label="Google Drive"
        items={[
          { value: 'browse', label: 'Browse', content: <Browse /> },
          { value: 'space', label: 'Space and checks', content: <Space /> },
        ]}
      />
    </Stack>
  );
}

const grid = { display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 220px), 1fr))' };
const START: Ask = { search: '', kind: '', folder: '', drive: '', pageToken: '' };

function Browse() {
  const { org } = usePortal();
  const [ask, setAsk] = useState<Ask>(START);
  const [trail, setTrail] = useState<{ id: string; name: string }[]>([]);
  const [pages, setPages] = useState<string[]>([]);
  const [picked, setPicked] = useState<string[]>([]);
  const [taking, setTaking] = useState(false);
  const [sharing, setSharing] = useState<DriveFile | null>(null);
  const status = useApi<Status>(statusPath(org.slug));
  const drives = useApi<{ drives: { id: string; name: string }[] }>(drivesPath(org.slug));
  const list = useApi<Listing>(filesPath(org.slug, ask));
  const set = (change: Partial<Ask>) => { setAsk({ ...ask, pageToken: '', ...change }); setPages([]); setPicked([]); };
  const open = (f: DriveFile) => { setTrail([...trail, { id: f.id, name: f.name }]); set({ folder: f.id }); };
  const back = (n: number) => { const t = trail.slice(0, n); setTrail(t); set({ folder: t.at(-1)?.id ?? '' }); };
  const toggle = (id: string) => setPicked(picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id]);
  const s = status.data;
  const d = list.data;
  return (
    <Stack spacing={2}>
      {s && !s.connected && <Alert severity="warning">{s.error} Connect a Google Drive in the Integrations portal.</Alert>}
      {s?.connected && !s.canBrowse && <Alert severity="info">The connection sees only files made through it. Set its access to “read” or “manage” in the Integrations portal and authorize again to browse the whole Drive.</Alert>}
      <Stack direction={{ xs: 'column', md: 'row' }} spacing={2}>
        <TextField label="Search the Drive" value={ask.search} onChange={(e) => set({ search: e.target.value })} />
        <TextField select label="Kind" value={ask.kind} onChange={(e) => set({ kind: e.target.value })} sx={{ minWidth: 180 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          {Object.entries(KINDS).map(([v, l]) => <MenuItem key={v} value={v}>{l}</MenuItem>)}
        </TextField>
        {(drives.data?.drives.length ?? 0) > 0 && (
          <TextField select label="Drive" value={ask.drive} onChange={(e) => { setTrail([]); set({ drive: e.target.value, folder: '' }); }} sx={{ minWidth: 200 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
            <MenuItem value="">My Drive and shared with me</MenuItem>
            {drives.data!.drives.map((x) => <MenuItem key={x.id} value={x.id}>{x.name}</MenuItem>)}
          </TextField>
        )}
      </Stack>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }} component="nav" aria-label="Where you are">
        <Button size="small" onClick={() => back(0)}>Drive</Button>
        {trail.map((t, n) => <Button key={t.id} size="small" onClick={() => back(n + 1)}>{`› ${t.name}`}</Button>)}
        <Box sx={{ flex: 1 }} />
        <Button variant="contained" disabled={picked.length === 0} onClick={() => setTaking(true)}>Take {plural(picked.length, 'file', 'files')} into the library</Button>
      </Stack>
      {!d && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {d?.incomplete && <Alert severity="info">The Drive did not search everywhere; some files may be missing.</Alert>}
      {d?.files.length === 0 && <Empty>No file fits.</Empty>}
      <Box sx={grid}>
        {d?.files.map((f) => (
          <Paper key={f.id} variant="outlined" sx={{ p: 1.5, display: 'flex', flexDirection: 'column', gap: 1 }} component="article" aria-label={f.name}>
            {f.thumbnail && <Box component="img" src={f.thumbnail} alt="" loading="lazy" referrerPolicy="no-referrer" sx={{ width: '100%', aspectRatio: '4 / 3', objectFit: 'cover', borderRadius: 1 }} />}
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              {takes(f) && <Checkbox checked={picked.includes(f.id)} onChange={() => toggle(f.id)} slotProps={{ input: { 'aria-label': `Pick ${f.name}` } }} />}
              <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{f.name}</Typography>
            </Stack>
            <Typography variant="caption" color="text.secondary">
              {[KINDS[f.kind] ?? 'File', f.size !== null && fileSize(f.size), f.width && f.height ? `${f.width}×${f.height}` : '', f.modifiedAt && formatDateTime(f.modifiedAt), f.owners.join(', ')].filter(Boolean).join(' · ')}
            </Typography>
            {f.shared && <StatusChip label="Shared" tone="info" />}
            <Stack direction="row" spacing={1} sx={{ mt: 'auto', flexWrap: 'wrap' }}>
              {f.kind === 'folder' && <Button size="small" onClick={() => open(f)}>Open</Button>}
              <Button size="small" onClick={() => setSharing(f)} aria-label={`Sharing of ${f.name}`}>Sharing</Button>
              {f.link && <Link href={f.link} target="_blank" rel="noopener noreferrer" sx={{ alignSelf: 'center' }}>In Drive</Link>}
            </Stack>
          </Paper>
        ))}
      </Box>
      <Stack direction="row" spacing={1}>
        {pages.length > 0 && <Button onClick={() => { const p = pages.slice(0, -1); setPages(p); setAsk({ ...ask, pageToken: p.at(-1) ?? '' }); }}>Back</Button>}
        {d?.nextPageToken && <Button onClick={() => { setPages([...pages, d.nextPageToken]); setAsk({ ...ask, pageToken: d.nextPageToken }); }}>More files</Button>}
      </Stack>
      {taking && <TakeDialog files={picked} onClose={() => setTaking(false)} onDone={() => setPicked([])} />}
      {sharing && <Sharing file={sharing} canShare={Boolean(s?.canShare)} onClose={() => setSharing(null)} />}
    </Stack>
  );
}

function TakeDialog({ files: picked, onClose, onDone }: Readonly<{ files: string[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  // The page forgets the picks once they are taken; the dialog keeps them to say how it went.
  const [files] = useState(picked);
  const [took, setTook] = useState<Took | null>(null);
  const form = useSchemaForm(takeSchema, {
    defaultValues: { folder: '', kind: '' },
    onSubmit: async (v) => {
      setTook(await take(org.slug, { files, folder: v.folder, kind: v.kind, tags: ['drive'] }));
      onDone();
    },
  });
  return (
    <FormDialog title={`Take ${plural(files.length, 'file', 'files')} into the library`} description="Pictures and PDFs of at most 8 MB come in; the library remembers where in the Drive they came from." submitLabel="Take them" form={form} onClose={onClose} disabled={took !== null}>
      <FormText name="folder" label="Folder of the library" hint="Like Brand/Logos; empty for the top." />
      <FormSelect name="kind" label="For" none="Let each file say" options={[{ value: 'logo', label: 'Logo' }, { value: 'background', label: 'Background' }, { value: 'photo', label: 'Photo' }, { value: 'sticker', label: 'Sticker' }, { value: 'document', label: 'Document' }]} />
      {took && (
        <Alert severity={took.took === files.length ? 'success' : 'warning'}>
          {`${plural(took.took, 'file came', 'files came')} into the library.`}
          {took.files.filter((f) => !f.ok).map((f) => <span key={f.file}>{` ${f.error}`}</span>)}
        </Alert>
      )}
    </FormDialog>
  );
}

function Sharing({ file, canShare, onClose }: Readonly<{ file: DriveFile; canShare: boolean; onClose: () => void }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const list = useApi<{ permissions: Permission[] }>(permissionsPath(org.slug, file.id));
  const form = useSchemaForm(shareSchema, {
    defaultValues: { type: 'user', role: 'reader', email: '', domain: '', notify: true },
    onSubmit: async (v) => {
      await share(org.slug, file.id, v);
      form.reset({ ...v, email: '', domain: '' });
      list.reload();
    },
  });
  const to = useWatch({ control: form.control, name: 'type' });
  const remove = async (p: Permission) => {
    const who = p.email ?? p.domain ?? WHO[p.type];
    if (await confirm({ title: `Stop sharing with ${who}?`, message: 'They lose the access the share gave.', confirmLabel: 'Stop sharing', destructive: true })) {
      await run(() => unshare(org.slug, file.id, p.id), 'The share was taken back.');
      list.reload();
    }
  };
  const able = manager && canShare;
  return (
    <FormDialog title={`Sharing of ${file.name}`} submitLabel="Share" form={form} onClose={onClose} disabled={!able}>
      {!list.data && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {list.data?.permissions.length === 0 && <Typography variant="body2">Shared with nobody.</Typography>}
      {list.data?.permissions.map((p) => (
        <Stack key={p.id} direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Typography variant="body2" sx={{ flex: 1 }}>{p.name ?? p.email ?? p.domain ?? WHO[p.type] ?? p.type}</Typography>
          <StatusChip label={ROLES[p.role] ?? p.role} />
          {able && p.role !== 'owner' && <Button size="small" color="error" disabled={busy} onClick={() => void remove(p)} aria-label={`Stop sharing with ${p.email ?? p.domain ?? WHO[p.type]}`}>Remove</Button>}
        </Stack>
      ))}
      {!manager && <Alert severity="info">Only owners and admins share files.</Alert>}
      {manager && !canShare && <Alert severity="info">Sharing needs the access “manage” on the Google Drive connection in the Integrations portal.</Alert>}
      {able && (
        <>
          <FormSelect name="type" label="Share with" options={Object.entries(WHO).map(([value, label]) => ({ value, label }))} />
          {(to === 'user' || to === 'group') && <FormText name="email" label="Email" required />}
          {to === 'domain' && <FormText name="domain" label="Domain" hint="Like example.com" required />}
          <FormSelect name="role" label="They may" options={['reader', 'commenter', 'writer'].map((value) => ({ value, label: ROLES[value] }))} />
          {(to === 'user' || to === 'group') && <FormSwitch name="notify" label="Google tells them by email" />}
        </>
      )}
    </FormDialog>
  );
}

function Space() {
  const { org, session } = usePortal();
  const status = useApi<Status>(statusPath(org.slug));
  const [counted, setCounted] = useState<Count | null>(null);
  const [busy, run] = useRun();
  const s = status.data;
  if (!s) return status.error ? <Problem error={status.error} retry={status.reload} /> : <Loading />;
  const st = s.storage;
  const go = () => run(async () => setCounted(await count(org.slug, '')));
  return (
    <Stack spacing={2}>
      {s.connected && (
        <Paper variant="outlined" sx={{ p: 2 }}>
          <Typography sx={{ fontWeight: 600 }}>{s.name ? `${s.name} (${s.email})` : s.email}</Typography>
          <Typography variant="body2" color="text.secondary">{`Reaches: ${ACCESS[s.access ?? 'own']}. New files go into the folder “${s.folder || 'DashApp'}”.`}</Typography>
          {st && (
            <Typography variant="body2">
              {st.limit ? `${fileSize(st.usage ?? 0)} of ${fileSize(st.limit)} used (${s.percentUsed}%)` : `${fileSize(st.usage ?? 0)} used, no limit`}
              {`: ${fileSize(st.drive ?? 0)} in the Drive, ${fileSize(st.trash ?? 0)} in the bin.`}
            </Typography>
          )}
        </Paper>
      )}
      <Stack spacing={1} component="section" aria-label="Checks">
        {s.checks.map((c) => <Alert key={c.id} severity={c.ok ? 'success' : 'warning'}>{c.text}</Alert>)}
      </Stack>
      {s.connected && canManage(session, org) && (
        <Stack spacing={2} component="section" aria-label="What the Drive holds">
          <Button variant="outlined" disabled={busy} onClick={() => void go()} sx={{ alignSelf: 'flex-start' }}>{busy ? 'Counting…' : 'Count what the Drive holds'}</Button>
          {counted && (
            <>
              <Typography variant="body2">
                {`${plural(counted.files, 'file', 'files')}, ${fileSize(counted.totalBytes)}${counted.truncated ? ' (the first 5,000 files)' : ''}. `}
                {counted.byKind.map((k) => `${KINDS[k.kind] ?? k.kind}: ${formatValue(k.count, 'number')} (${fileSize(k.bytes)})`).join(' · ')}
              </Typography>
              {counted.duplicates.groups.length === 0 ? <Empty>No file is there twice.</Empty> : (
                <Alert severity="info">{`${fileSize(counted.duplicates.wastedBytes)} are copies of files that are there already.`}</Alert>
              )}
              {counted.duplicates.groups.map((g) => (
                <Paper key={g.files[0].id} variant="outlined" sx={{ p: 1.5 }}>
                  <Typography variant="body2" sx={{ fontWeight: 600 }}>{`${plural(g.files.length, 'copy', 'copies')} of ${fileSize(g.size)}`}</Typography>
                  {g.files.map((f) => <Typography key={f.id} variant="body2">{f.link ? <Link href={f.link} target="_blank" rel="noopener noreferrer">{f.name}</Link> : f.name}</Typography>)}
                </Paper>
              ))}
            </>
          )}
        </Stack>
      )}
    </Stack>
  );
}
