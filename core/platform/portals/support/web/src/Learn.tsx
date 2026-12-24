/**
 * The Learning console: the training videos the person may watch, with how far they got in each. A library with
 * search and filters (topic, area, playlist, language, what they have watched), the videos they are in the middle of,
 * what to watch next, and a player where the video starts again where they stopped, the chapters jump, a playlist
 * leads from one video to the next, and a video can be marked finished or started again. The server decides who may
 * see which video (`Who may watch` of the learning), so this page shows only what it is sent.
 */
import {
  errorMessage, fileUrl, hiddenText, SectionHeader, useApi, useDebounced, useParam, usePortal,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Card from '@mui/material/Card';
import CardActionArea from '@mui/material/CardActionArea';
import CardContent from '@mui/material/CardContent';
import Chip from '@mui/material/Chip';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import LinearProgress from '@mui/material/LinearProgress';
import List from '@mui/material/List';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  libraryPath, restartLearning, saveProgress, watchPath, type LearnItem, type LearnLibrary, type LearnQuery, type Progress, type WatchAnswer,
} from './api.ts';
import { Loading, Problem, SelectField, type Option } from './common.tsx';
import { clockOf } from './schemas.ts';
import { WatchPlayer } from './WatchPlayer.tsx';

const SHOW: Option[] = [
  { value: 'todo', label: 'Not finished' },
  { value: 'started', label: 'Started' },
  { value: 'done', label: 'Finished' },
];
const NONE: LearnQuery = { q: '', topic: '', area: '', playlist: '', language: '', show: '', page: 1 };

/** How long a video is: 1:05, or "No length" when it is not known. */
const lengthOf = (seconds: number) => (seconds > 0 ? clockOf(seconds * 1000) : 'No length');

export function Learn({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [ask, setAsk] = useState<LearnQuery>(NONE);
  const [open, setOpen] = useParam('watch');
  const settled = useDebounced(ask);
  const library = useApi<LearnLibrary>(libraryPath(org.slug, settled));
  const set = (change: Partial<LearnQuery>) => setAsk((now) => ({ ...now, page: 1, ...change }));
  const data = library.data;
  const facets = data?.facets;
  const narrowed = Object.values({ ...ask, page: 0 }).some((v) => v !== '' && v !== 0);

  const options = (list: ReadonlyArray<{ value: string; label: string; count: number }> | undefined): Option[] =>
    (list ?? []).map((o) => ({ value: o.value, label: `${o.label} (${o.count})` }));

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Training videos for you. Where you stop is kept, so you can go on later." />
      {library.error && !data && <Problem error={library.error} retry={library.reload} />}
      {!data && !library.error && <Loading />}
      {data && (
        <>
          <Stack spacing={0.5}>
            <Typography variant="body2" color="text.secondary">{`${data.stats.done} of ${data.stats.total} finished`}</Typography>
            <LinearProgress variant="determinate" value={data.stats.total ? (data.stats.done * 100) / data.stats.total : 0} aria-label="Finished videos" />
          </Stack>
          {data.continue.length > 0 && <Row title="Continue watching" items={data.continue} onOpen={setOpen} />}
          {data.next.length > 0 && <Row title="Watch next" items={data.next} onOpen={setOpen} />}
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5} sx={{ flexWrap: 'wrap', alignItems: { sm: 'center' } }}>
            <TextField size="small" label="Search" value={ask.q} onChange={(e) => set({ q: e.target.value })} sx={{ minWidth: 200 }} />
            <Box sx={{ minWidth: 180 }}><SelectField label="Topic" value={ask.topic} onChange={(topic) => set({ topic })} options={options(facets?.topics)} all="All topics" /></Box>
            <Box sx={{ minWidth: 180 }}><SelectField label="Area" value={ask.area} onChange={(area) => set({ area })} options={options(facets?.areas)} all="All areas" /></Box>
            <Box sx={{ minWidth: 180 }}><SelectField label="Playlist" value={ask.playlist} onChange={(playlist) => set({ playlist })} options={options(facets?.playlists)} all="All playlists" /></Box>
            <Box sx={{ minWidth: 180 }}><SelectField label="Language" value={ask.language} onChange={(language) => set({ language })} options={options(facets?.languages)} all="All languages" /></Box>
            <Box sx={{ minWidth: 180 }}><SelectField label="Show" value={ask.show} onChange={(show) => set({ show })} options={SHOW} all="Everything" /></Box>
            {narrowed && <Button color="inherit" onClick={() => setAsk(NONE)}>Clear filters</Button>}
          </Stack>
          {data.items.length === 0 && (
            <Typography variant="body2" color="text.secondary">{narrowed ? 'No video matches. Change or clear the filters.' : 'There are no videos for you yet.'}</Typography>
          )}
          <Box role="list" aria-label="Videos" sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, 1fr)', lg: 'repeat(3, 1fr)' } }}>
            {data.items.map((item) => <Cell key={item.id} item={item} onOpen={setOpen} />)}
          </Box>
          {data.total > data.pageSize && (
            <Pagination page={data.page} count={Math.ceil(data.total / data.pageSize)} onChange={(_, page) => setAsk((now) => ({ ...now, page }))} aria-label="Pages" />
          )}
        </>
      )}
      {open && <Watching id={open} onOpen={setOpen} onClose={() => { setOpen(null); library.reload(); }} />}
    </Stack>
  );
}

/** A short row of videos with a heading: what to go on with, or watch next. */
function Row({ title, items, onOpen }: Readonly<{ title: string; items: LearnItem[]; onOpen: (id: string) => void }>) {
  return (
    <Stack spacing={1} component="section" aria-label={title}>
      <Typography variant="subtitle1" component="h2">{title}</Typography>
      <Box role="list" aria-label={title} sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, 1fr)', lg: 'repeat(3, 1fr)' } }}>
        {items.map((item) => <Cell key={item.id} item={item} onOpen={onOpen} />)}
      </Box>
    </Stack>
  );
}

/** One video as a card: cover, name, what it is about, its length and how far the person got. */
function Cell({ item, onOpen }: Readonly<{ item: LearnItem; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const p = item.progress;
  return (
    <Card role="listitem" variant="outlined">
      <CardActionArea onClick={() => onOpen(item.id)}>
        {item.thumbnail && <Box component="img" src={fileUrl(org.slug, item.thumbnail)} alt="" loading="lazy" sx={{ width: '100%', height: 140, objectFit: 'cover', display: 'block' }} />}
        <CardContent>
          {/* The button's name is what the card shows, after this word: a name of its own would hide the rest from speech input. */}
          <Box component="span" sx={hiddenText}>Watch </Box>
          <Stack spacing={0.75}>
            <Typography variant="subtitle2">{item.title}</Typography>
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>
              {item.topicLabel && <Chip size="small" label={item.topicLabel} />}
              {item.areaLabel && <Chip size="small" variant="outlined" label={item.areaLabel} />}
              {item.playlistTitle && <Chip size="small" variant="outlined" label={`${item.playlistTitle} · ${item.position}`} />}
              <Chip size="small" variant="outlined" label={lengthOf(item.durationSec)} />
              {p?.done && <Chip size="small" color="success" label="Finished" />}
            </Stack>
            {p && !p.done && <LinearProgress variant="determinate" value={p.percent} aria-label={`${item.title}: ${p.percent}% watched`} />}
          </Stack>
        </CardContent>
      </CardActionArea>
    </Card>
  );
}

/** The player of one video, with its playlist and what comes next. */
function Watching({ id, onOpen, onClose }: Readonly<{ id: string; onOpen: (id: string) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const loaded = useApi<WatchAnswer>(watchPath(org.slug, id));
  const [progress, setProgress] = useState<{ of: string; value: Progress | null } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  const w = loaded.data?.item.id === id ? loaded.data : null;

  if (!w) {
    return (
      <Dialog open onClose={onClose} fullWidth maxWidth="md" slotProps={{ paper: { 'aria-label': 'Video' } }}>
        <DialogContent>{loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />}</DialogContent>
        <DialogActions><Button color="inherit" onClick={onClose}>Close</Button></DialogActions>
      </Dialog>
    );
  }
  const mine = progress?.of === id ? progress.value : w.progress;
  const keep = async (body: { positionSec?: number; done?: boolean }) => {
    setProblem(null);
    try {
      setProgress({ of: id, value: (await saveProgress(org.slug, id, body)).progress });
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };
  const again = async () => {
    setProblem(null);
    try {
      await restartLearning(org.slug, id);
      setProgress({ of: id, value: null });
      setRound((n) => n + 1);
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };
  const playlist = w.playlist;
  const more = w.next.filter((n) => !playlist?.items.some((i) => i.id === n.id));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="watch-title">
      <DialogTitle id="watch-title">{w.item.title}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={1.5}>
          {w.videoUrl ? (
            <WatchPlayer
              key={`${id}-${round}`}
              title={w.item.title}
              src={w.videoUrl}
              label={w.item.languageLabel}
              poster={w.item.thumbnail ? fileUrl(org.slug, w.item.thumbnail) : undefined}
              versions={w.audioVersions}
              tracks={w.subtitles.map((t) => ({ key: t.url, language: t.language, src: t.url }))}
              chapters={w.chapters}
              resumeAt={round > 0 ? 0 : w.progress?.resumeSec}
              onMove={(positionSec) => void keep({ positionSec })}
            />
          ) : <Alert severity="warning">This video has no file to play.</Alert>}
          {w.item.description && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{w.item.description}</Typography>}
          <Typography variant="body2" color={mine?.done ? 'success.main' : 'text.secondary'}>
            {mine?.done ? 'You finished this video.' : mine && mine.percent > 0 ? `${mine.percent}% watched.` : 'Not started.'}
          </Typography>
          {problem && <Alert severity="error">{problem}</Alert>}
          {playlist && (
            <Box component="nav" aria-label={`Playlist: ${playlist.title}`}>
              <Typography variant="subtitle2">{`Playlist: ${playlist.title}`}</Typography>
              <List dense disablePadding>
                {playlist.items.map((i, n) => (
                  <ListItemButton key={i.id} selected={i.current} onClick={() => onOpen(i.id)} sx={{ minHeight: 44 }}>
                    <ListItemText primary={`${n + 1}. ${i.title}`} secondary={`${lengthOf(i.durationSec)}${i.done ? ' · Finished' : ''}`} />
                  </ListItemButton>
                ))}
              </List>
            </Box>
          )}
          {more.length > 0 && (
            <Box component="nav" aria-label="Watch next">
              <Typography variant="subtitle2">Watch next</Typography>
              <List dense disablePadding>
                {more.map((n) => <ListItemButton key={n.id} onClick={() => onOpen(n.id)} sx={{ minHeight: 44 }}><ListItemText primary={n.title} secondary={lengthOf(n.durationSec)} /></ListItemButton>)}
              </List>
            </Box>
          )}
        </Stack>
      </DialogContent>
      <DialogActions sx={{ flexWrap: 'wrap' }}>
        {playlist?.previous && <Button color="inherit" onClick={() => onOpen(playlist.previous!)}>Previous video</Button>}
        {mine && <Button color="inherit" onClick={() => void again()}>Start again</Button>}
        <Button color="inherit" onClick={() => void keep({ done: !mine?.done })}>{mine?.done ? 'Mark as not finished' : 'Mark as finished'}</Button>
        <Button color="inherit" onClick={onClose}>Close</Button>
        {playlist?.next && <Button variant="contained" color="inherit" onClick={() => onOpen(playlist.next!)}>Next video</Button>}
      </DialogActions>
    </Dialog>
  );
}
