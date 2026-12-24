/**
 * Playlists: ordered groups of learnings that are watched one after the other. Each playlist shows its videos in order,
 * with buttons to move one up or down, take it out or add one that is in no playlist. The order is kept as it is
 * changed. A playlist is made, renamed or hidden in its form, and deleted once it is empty.
 */
import {
  errorMessage, FormNumber, FormSelect, FormSwitch, FormText, SectionHeader, useApi, useChoices, useConfirm, usePortal, useSchemaForm, FormDialog,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import CardContent from '@mui/material/CardContent';
import Chip from '@mui/material/Chip';
import IconButton from '@mui/material/IconButton';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import ArrowDownward from '@mui/icons-material/ArrowDownward';
import ArrowUpward from '@mui/icons-material/ArrowUpward';
import Close from '@mui/icons-material/Close';
import { useState } from 'react';
import {
  deletePlaylist, orderPlaylist, playlistsPath, savePlaylist, type Playlist, type Playlists as Overview, type PlaylistVideo,
} from './api.ts';
import { Chip as StatusChip, Loading, Problem, SelectField } from './common.tsx';
import { playlistSchema } from './schemas.ts';

export function Playlists({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const loaded = useApi<Overview>(playlistsPath(org.slug));
  const [editing, setEditing] = useState<Playlist | 'new' | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [fresh, setFresh] = useState<Overview | null>(null);
  const data = fresh ?? loaded.data;

  const act = async (run: () => Promise<Overview | void>) => {
    setProblem(null);
    try {
      const next = await run();
      if (next) setFresh(next);
      else {
        setFresh(null);
        loaded.reload();
      }
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };
  const remove = async (p: Playlist) => {
    if (!await confirm({ title: `Delete “${p.title}”?`, message: 'The playlist goes. Its videos stay.', destructive: true })) return;
    await act(async () => { await deletePlaylist(org.slug, p.id); });
  };

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Groups of videos watched one after the other. A video is in one playlist at most."
        actions={<Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New playlist</Button>}
      />
      {problem && <Alert severity="error">{problem}</Alert>}
      {loaded.error && !data && <Problem error={loaded.error} retry={loaded.reload} />}
      {!data && !loaded.error && <Loading />}
      {data && data.items.length === 0 && <Typography variant="body2" color="text.secondary">No playlists yet.</Typography>}
      {data?.items.map((p) => (
        <Card key={p.id} variant="outlined">
          <CardContent>
            <Stack spacing={1}>
              <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
                <Typography variant="h6" component="h2" sx={{ flex: 1 }}>{p.title}</Typography>
                {p.areaLabel && <Chip size="small" variant="outlined" label={p.areaLabel} />}
                {!p.active && <Chip size="small" label="Hidden" />}
                <Button size="small" color="inherit" onClick={() => setEditing(p)} aria-label={`Edit ${p.title}`}>Edit</Button>
                <Button size="small" color="error" onClick={() => void remove(p)} aria-label={`Delete ${p.title}`}>Delete</Button>
              </Stack>
              {p.description && <Typography variant="body2" color="text.secondary">{p.description}</Typography>}
              <Videos playlist={p} unplaced={data.unplaced} onOrder={(ids) => void act(() => orderPlaylist(org.slug, p.id, ids))} />
            </Stack>
          </CardContent>
        </Card>
      ))}
      {data && data.unplaced.length > 0 && (
        <Typography variant="body2" color="text.secondary">{`${data.unplaced.length} ${data.unplaced.length === 1 ? 'video is' : 'videos are'} in no playlist.`}</Typography>
      )}
      {editing && <PlaylistDialog playlist={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); void act(async () => undefined); }} />}
    </Stack>
  );
}

/** The videos of one playlist, in order, and the one to add. */
function Videos({ playlist, unplaced, onOrder }: Readonly<{ playlist: Playlist; unplaced: PlaylistVideo[]; onOrder: (ids: string[]) => void }>) {
  const [adding, setAdding] = useState('');
  const ids = playlist.videos.map((v) => v.id);
  const move = (at: number, by: number) => {
    const next = [...ids];
    next.splice(at + by, 0, ...next.splice(at, 1));
    onOrder(next);
  };
  return (
    <Stack spacing={1}>
      {playlist.videos.length === 0 && <Typography variant="body2" color="text.secondary">No videos in this playlist.</Typography>}
      <List dense disablePadding aria-label={`Videos of ${playlist.title}`}>
        {playlist.videos.map((v, at) => (
          <ListItem
            key={v.id}
            divider
            secondaryAction={(
              <Stack direction="row">
                <IconButton size="small" aria-label={`Move ${v.title} up`} disabled={at === 0} onClick={() => move(at, -1)}><ArrowUpward fontSize="small" /></IconButton>
                <IconButton size="small" aria-label={`Move ${v.title} down`} disabled={at === ids.length - 1} onClick={() => move(at, 1)}><ArrowDownward fontSize="small" /></IconButton>
                <IconButton size="small" aria-label={`Take ${v.title} out`} onClick={() => onOrder(ids.filter((i) => i !== v.id))}><Close fontSize="small" /></IconButton>
              </Stack>
            )}
          >
            <ListItemText primary={`${at + 1}. ${v.title}`} secondary={<StatusChip value={v.status} />} slotProps={{ secondary: { component: 'div' } }} />
          </ListItem>
        ))}
      </List>
      {unplaced.length > 0 && (
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <SelectField label={`Add to ${playlist.title}`} value={adding} onChange={setAdding} options={unplaced.map((v) => ({ value: v.id, label: v.title }))} />
          <Button color="inherit" disabled={!adding} onClick={() => { onOrder([...ids, adding]); setAdding(''); }}>Add video</Button>
        </Stack>
      )}
    </Stack>
  );
}

function PlaylistDialog({ playlist, onClose, onDone }: Readonly<{ playlist: Playlist | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const areas = useChoices('learning-playlists', 'area');
  const form = useSchemaForm(playlistSchema, {
    defaultValues: {
      title: playlist?.title ?? '', description: playlist?.description ?? '', area: playlist?.area ?? '',
      sortOrder: String(playlist?.sortOrder ?? 0), active: playlist?.active ?? true,
    },
    onSubmit: async (values) => {
      await savePlaylist(org.slug, { ...values, ...(playlist ? { version: playlist.version } : {}) }, playlist?.id);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={playlist ? 'Edit playlist' : 'New playlist'} submitLabel={playlist ? 'Save' : 'Add playlist'} onClose={onClose}>
      <FormText name="title" label="Name" size="small" />
      <FormText name="description" label="About" size="small" multiline minRows={2} />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormSelect name="area" label="Area" size="small" none="No area" options={areas.offered(playlist?.area)} />
        <FormNumber name="sortOrder" label="Order" size="small" />
      </Stack>
      <FormSwitch name="active" label="Shown in the Learning console" />
    </FormDialog>
  );
}
