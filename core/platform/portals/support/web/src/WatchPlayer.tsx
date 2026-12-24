/**
 * The player of a learning: the video with its subtitles, the switch to the other languages it is heard in, and its
 * chapters beside it. A chapter jumps to its time, and the one the video is in is marked. Where the person is gets
 * told now and then (every few seconds, when they pause and when the video ends), so the page can keep their place; a
 * video that has a place to start from starts there.
 */
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import List from '@mui/material/List';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import type { Chapter } from './api.ts';
import { type Heard, useHeard } from './Heard.tsx';
import { clockOf } from './schemas.ts';
import { languageName } from './Subtitles.tsx';

/** Seconds of playing between two reports of where the person is. */
const HEARTBEAT = 10;

export type WatchProps = Readonly<{
  title: string;
  src: string;
  /** The name of the language the video itself is spoken in. */
  label: string;
  poster?: string;
  versions: readonly Heard[];
  tracks: ReadonlyArray<{ key: string; language: string; src: string }>;
  chapters: readonly Chapter[];
  /** Where to start, in seconds. */
  resumeAt?: number;
  /** Where the person is (whole seconds) and whether the video ended; none when nothing is kept. */
  onMove?: (positionSec: number, ended: boolean) => void;
  /** The video was started or went on. */
  onPlay?: () => void;
  /** The picture is taller than wide: it gets more room. */
  vertical?: boolean | null;
}>;

const startPlaying = (media: HTMLMediaElement) => {
  media.play().catch(() => undefined);
};

export function WatchPlayer({ title, src, label, poster, versions, tracks, chapters, resumeAt = 0, onMove, onPlay, vertical }: WatchProps) {
  const [broken, setBroken] = useState(false);
  const [now, setNow] = useState(0);
  const heard = useHeard(src, label, versions);
  const video = heard.videoProps.ref;
  const reported = useRef(0);
  const resumed = useRef(false);

  const tell = (ended: boolean) => {
    const at = video.current!.currentTime;
    reported.current = at;
    onMove!(Math.floor(at), ended);
  };
  const jump = (sec: number) => {
    const el = video.current!;
    el.currentTime = sec;
    setNow(sec);
    startPlaying(el);
  };
  const here = chapters.findLast((c) => c.startSec <= now);

  if (broken) return <Alert severity="warning">This video does not play here. Check that its link opens the video file itself, for everyone.</Alert>;
  return (
    <Stack spacing={1.5}>
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', md: chapters.length > 0 ? 'minmax(0, 1fr) 240px' : '1fr' }, alignItems: 'start' }}>
        <Stack spacing={1}>
          <Box
            component="video"
            controls
            playsInline
            preload="metadata"
            {...heard.videoProps}
            poster={poster}
            onError={() => setBroken(true)}
            onLoadedMetadata={(e: { currentTarget: HTMLVideoElement }) => {
              heard.videoProps.onLoadedMetadata();
              if (resumeAt > 0 && !resumed.current) {
                resumed.current = true;
                e.currentTarget.currentTime = resumeAt;
              }
            }}
            onTimeUpdate={(e: { currentTarget: HTMLVideoElement }) => {
              setNow(e.currentTarget.currentTime);
              if (onMove && Math.abs(e.currentTarget.currentTime - reported.current) >= HEARTBEAT) tell(false);
            }}
            onPause={(e: { currentTarget: HTMLVideoElement }) => {
              heard.videoProps.onPause();
              if (onMove && !e.currentTarget.ended) tell(false);
            }}
            onPlay={() => {
              heard.videoProps.onPlay();
              onPlay?.();
            }}
            onEnded={() => onMove && tell(true)}
            aria-label={`Video: ${title}`}
            sx={{ width: '100%', maxHeight: vertical ? 520 : 420, bgcolor: 'common.black', borderRadius: 1 }}
          >
            {tracks.map((t) => <track key={t.key} kind="subtitles" srcLang={t.language} label={languageName(t.language)} src={t.src} />)}
          </Box>
          {heard.switcher}
        </Stack>
        {chapters.length > 0 && (
          <Box component="nav" aria-label="Chapters">
            <Typography variant="subtitle2" sx={{ mb: 0.5 }}>Chapters</Typography>
            <List dense disablePadding sx={{ maxHeight: 360, overflow: 'auto' }}>
              {chapters.map((c) => (
                <ListItemButton key={c.startSec} selected={c === here} aria-current={c === here ? 'true' : undefined} onClick={() => jump(c.startSec)} sx={{ minHeight: 44 }}>
                  <ListItemText primary={c.title} secondary={clockOf(c.startSec * 1000)} />
                </ListItemButton>
              ))}
            </List>
          </Box>
        )}
      </Box>
    </Stack>
  );
}
