/**
 * The language a learning's video is heard in. A learning can hold the same recording in other languages, each a video
 * or only a sound track. Switching keeps the playhead: a video takes the player's place where it was, a sound track
 * plays over the video with the video's own sound off, in step with it.
 */
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { type ReactNode, useRef, useState } from 'react';

/** One other language of a learning, ready to play. */
export type Heard = { language: string; label: string; url: string; kind: string };
type Moment = { at: number; playing: boolean };

/** Starts a player; a browser that will not start it on its own leaves it for the person to press play. */
const start = (media: HTMLMediaElement) => {
  media.play().catch(() => undefined);
};

/**
 * The player's source and sound for the language picked, the handlers the `<video>` needs, and the switch to show
 * under it (nothing when there are no other languages).
 */
export function useHeard(own: string, ownLabel: string, versions: readonly Heard[]) {
  const video = useRef<HTMLVideoElement>(null);
  const sound = useRef<HTMLAudioElement>(null);
  const moved = useRef<Moment | null>(null);
  const [on, setOn] = useState('');
  const chosen = versions.find((v) => v.language === on);
  const audio = chosen?.kind === 'audio' ? chosen.url : null;
  const src = chosen && !audio ? chosen.url : own;

  const choose = (language: string) => {
    const next = versions.find((v) => v.language === language);
    const nextSrc = next && next.kind !== 'audio' ? next.url : own;
    const player = video.current!;
    if (nextSrc !== src) moved.current = { at: player.currentTime, playing: !player.paused };
    setOn(language);
  };
  const follow = (run: (track: HTMLAudioElement, player: HTMLVideoElement) => void) => () => {
    if (sound.current) run(sound.current, video.current!);
  };
  const videoProps = {
    ref: video,
    src,
    muted: Boolean(audio),
    onLoadedMetadata: () => {
      const was = moved.current;
      if (!was) return;
      moved.current = null;
      video.current!.currentTime = was.at;
      if (was.playing) start(video.current!);
    },
    onPlay: follow((track, player) => {
      track.currentTime = player.currentTime;
      start(track);
    }),
    onPause: follow((track) => track.pause()),
    onSeeked: follow((track, player) => {
      track.currentTime = player.currentTime;
    }),
  };
  const choices = [{ language: '', label: ownLabel }, ...versions];
  const switcher: ReactNode = versions.length > 0 && (
    <Stack direction="row" role="group" aria-label="Language" sx={{ flexWrap: 'wrap', gap: 1 }}>
      {choices.map((c) => (
        <Button key={c.language} size="small" variant={c.language === on ? 'contained' : 'outlined'} color="inherit" aria-pressed={c.language === on} onClick={() => choose(c.language)} sx={{ minHeight: 44 }}>
          {c.label}
        </Button>
      ))}
      {audio && (
        <audio
          key={audio}
          ref={sound}
          src={audio}
          preload="auto"
          aria-label={`Sound: ${chosen!.label}`}
          onLoadedMetadata={(e) => {
            const player = video.current!;
            e.currentTarget.currentTime = player.currentTime;
            if (!player.paused) start(e.currentTarget);
          }}
        />
      )}
    </Stack>
  );
  return { videoProps, switcher };
}
