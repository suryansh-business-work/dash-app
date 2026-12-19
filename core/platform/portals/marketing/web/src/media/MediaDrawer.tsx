/** One file of the library: how it looks, what it is, and everything that uses it. */
import { DetailDrawer, fileSize, fileUrl, formatDateTime, KeyValues, PanelSection, sectionPath, useApi, usePortal, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Link as RouterLink } from 'react-router-dom';
import { list, str } from '../api.ts';
import { Loading, Problem, Status, useModule, useRun } from '../common.tsx';
import { mediaAddress } from '../planner/api.ts';
import { filePath, stored, type MediaDetail, type Used } from './api.ts';

/** A picture, a video that plays, or a link to the paper. */
export function Look({ file, height = 320 }: Readonly<{ file: PortalRecord; height?: number }>) {
  const { org } = usePortal();
  const f = stored(file);
  const name = str(file.values.name);
  const fit = { display: 'block', maxWidth: '100%', maxHeight: height, mx: 'auto', objectFit: 'contain' } as const;
  if (file.values.kind === 'video') {
    return (
      <Box component="video" src={str(file.values.address)} controls preload="metadata" aria-label={name} sx={fit}>
        <track kind="captions" />
      </Box>
    );
  }
  if (f?.mime.startsWith('image/')) return <Box component="img" src={fileUrl(org.slug, f.id)} alt={str(file.values.altText) || name} loading="lazy" sx={fit} />;
  return <Typography color="text.secondary" sx={{ py: 4, textAlign: 'center' }}>{f ? 'PDF' : 'No file'}</Typography>;
}

export function MediaDrawer({ id, onClose, onEdit, onMove, onDelete }: Readonly<{
  id: string; onClose: () => void; onEdit: (file: PortalRecord) => void; onMove: (id: string) => void; onDelete: (id: string, used: number) => void;
}>) {
  const { org } = usePortal();
  const info = useApi<MediaDetail>(filePath(org.slug, id));
  const [busy, run] = useRun();
  const kinds = useModule('media').fields.find((f) => f.key === 'kind')!.options!;
  const d = info.data;
  if (!d) {
    return <DetailDrawer open onClose={onClose} title="File">{info.error ? <Problem error={info.error} retry={info.reload} /> : <Loading />}</DetailDrawer>;
  }
  const v = d.file.values;
  const f = stored(d.file);
  const image = Boolean(f?.mime.startsWith('image/'));
  const open = f ? fileUrl(org.slug, f.id) : str(v.address);
  const copy = () => run(async () => {
    const link = image ? (await mediaAddress(org.slug, id)).url : str(v.address);
    await navigator.clipboard.writeText(link);
  }, 'Public address copied.');
  const size = [f && fileSize(f.size), d.width && d.height && `${d.width} × ${d.height} px`].filter(Boolean).join(' · ');
  const facts: Array<[string, string]> = [
    ['For', kinds.find((k) => k.value === v.kind)?.label ?? ''], ['Folder', str(v.folder) || 'Top of the library'], ['Size', size], ['Tags', list(v.tags).join(', ')],
    ['What it shows', str(v.altText)], ['Added', `${formatDateTime(d.file.createdAt)}, ${d.file.createdBy}`],
  ];
  return (
    <DetailDrawer
      open onClose={onClose} title={str(v.name)} subtitle={f?.name}
      footer={(
        <>
          <Button color="error" onClick={() => onDelete(id, d.usedIn.length)}>Delete</Button>
          <Button onClick={() => onMove(id)}>Move</Button>
          <Button variant="contained" onClick={() => onEdit(d.file)}>Change</Button>
        </>
      )}
    >
      <Look file={d.file} />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', my: 1.5 }}>
        <Button component="a" href={open} target="_blank" rel="noopener noreferrer">Open the file</Button>
        {(image || !f) && <Button disabled={busy} onClick={() => void copy()}>Copy public address</Button>}
      </Stack>
      <PanelSection title="About it">
        <KeyValues items={facts.filter(([, value]) => value)} />
        {str(v.cameFrom) && <Typography variant="body2" sx={{ overflowWrap: 'anywhere', mt: 1 }}>From <Link href={str(v.cameFrom)} target="_blank" rel="noopener noreferrer" variant="body2">{str(v.cameFrom)}</Link></Typography>}
      </PanelSection>
      <UsedIn places={d.usedIn} none="No banner, post, campaign or link uses it." />
    </DetailDrawer>
  );
}

/** Everything that uses a file or a banner. */
export const UsedIn = ({ places, none }: Readonly<{ places: Used[]; none: string }>) => (
  <PanelSection title={`Used in (${places.length})`}>
    {places.length === 0 && <Typography variant="body2" color="text.secondary">{none}</Typography>}
    <Stack component="ul" spacing={0.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>{places.map((u) => <Place key={`${u.module}:${u.id}`} used={u} />)}</Stack>
  </PanelSection>
);

function Place({ used: u }: Readonly<{ used: Used }>) {
  const { org, definition } = usePortal();
  const kind = definition.modules.find((m) => m.id === u.module)?.singular ?? u.module;
  return (
    <Box component="li" sx={{ display: 'flex', gap: 1, alignItems: 'center', flexWrap: 'wrap', minHeight: 44 }}>
      <Typography variant="body2" color="text.secondary">{kind}</Typography>
      <Link component={RouterLink} to={sectionPath(org.slug, u.module)} sx={{ flex: 1, minWidth: 140, py: 1.25 }}>{u.title || 'Without a name'}</Link>
      {u.status && <Status value={u.status} />}
    </Box>
  );
}
