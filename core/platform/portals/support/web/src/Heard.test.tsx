import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type Heard, useHeard } from './Heard.tsx';

const HINDI: Heard = { language: 'hi', label: 'Hindi', url: 'https://cdn.example.com/hi.mp3', kind: 'audio' };
const OTHER: Heard = { language: 'other', label: 'Other', url: 'https://cdn.example.com/other.mp4', kind: 'video' };

function Player({ versions }: Readonly<{ versions: Heard[] }>) {
  const heard = useHeard('https://cdn.example.com/en.mp4', 'English', versions);
  return (
    <>
      <video aria-label="Video" {...heard.videoProps} />
      {heard.switcher}
    </>
  );
}

type Media = HTMLMediaElement & { now?: number; stopped?: boolean };
let play: ReturnType<typeof vi.fn>;
let pause: ReturnType<typeof vi.fn>;
beforeEach(() => {
  play = vi.fn(async () => undefined);
  pause = vi.fn();
  Object.defineProperties(HTMLMediaElement.prototype, {
    currentTime: { configurable: true, get(this: Media) { return this.now ?? 0; }, set(this: Media, at: number) { this.now = at; } },
    paused: { configurable: true, get(this: Media) { return this.stopped ?? true; } },
    play: { configurable: true, value: play },
    pause: { configurable: true, value: pause },
  });
});
afterEach(() => vi.restoreAllMocks());

const at = (media: HTMLElement, seconds: number, playing: boolean) => Object.assign(media, { now: seconds, stopped: !playing });

describe('The language a video is heard in', () => {
  it('has no switch without other languages', () => {
    render(<Player versions={[]} />);
    expect(screen.queryByRole('group', { name: 'Language' })).not.toBeInTheDocument();
    fireEvent.play(screen.getByLabelText('Video'));
    expect(play).not.toHaveBeenCalled();
  });

  it('puts another video in its place at the same moment', async () => {
    render(<Player versions={[HINDI, OTHER]} />);
    const video = screen.getByLabelText<HTMLVideoElement>('Video');
    expect(screen.getByRole('button', { name: 'English' })).toHaveAttribute('aria-pressed', 'true');
    at(video, 12, true);
    await userEvent.click(screen.getByRole('button', { name: 'Other' }));
    expect(video).toHaveAttribute('src', OTHER.url);
    expect(screen.getByRole('button', { name: 'Other' })).toHaveAttribute('aria-pressed', 'true');
    at(video, 0, false);
    fireEvent.loadedMetadata(video);
    expect(video.currentTime).toBe(12);
    expect(play).toHaveBeenCalledTimes(1);
    fireEvent.loadedMetadata(video);
    expect(play).toHaveBeenCalledTimes(1);
    // Paused, it stays paused where it was.
    at(video, 20, false);
    await userEvent.click(screen.getByRole('button', { name: 'English' }));
    expect(video).toHaveAttribute('src', 'https://cdn.example.com/en.mp4');
    fireEvent.loadedMetadata(video);
    expect(video.currentTime).toBe(20);
    expect(play).toHaveBeenCalledTimes(1);
  });

  it('plays a sound track over the silent video, in step with it', async () => {
    render(<Player versions={[HINDI, OTHER]} />);
    const video = screen.getByLabelText<HTMLVideoElement>('Video');
    at(video, 5, true);
    await userEvent.click(screen.getByRole('button', { name: 'Hindi' }));
    expect(video).toHaveAttribute('src', 'https://cdn.example.com/en.mp4');
    expect(video.muted).toBe(true);
    const sound = screen.getByLabelText<HTMLAudioElement>('Sound: Hindi');
    expect(sound).toHaveAttribute('src', HINDI.url);
    fireEvent.loadedMetadata(sound);
    expect((sound as Media).now).toBe(5);
    expect(play).toHaveBeenCalledTimes(1);
    at(video, 7, false);
    fireEvent.loadedMetadata(sound);
    expect(play).toHaveBeenCalledTimes(1);
    fireEvent.pause(video);
    expect(pause).toHaveBeenCalledTimes(1);
    at(video, 30, false);
    fireEvent.seeked(video);
    expect((sound as Media).now).toBe(30);
    at(video, 31, true);
    fireEvent.play(video);
    expect((sound as Media).now).toBe(31);
    expect(play).toHaveBeenCalledTimes(2);
    // A video that was switched away from is put back at the same moment; the sound goes.
    await userEvent.click(screen.getByRole('button', { name: 'Other' }));
    expect(screen.queryByLabelText('Sound: Hindi')).not.toBeInTheDocument();
    expect(video.muted).toBe(false);
  });

  it('leaves the play button to the person when the browser will not start it', async () => {
    play.mockRejectedValueOnce(new Error('Not allowed'));
    render(<Player versions={[OTHER]} />);
    const video = screen.getByLabelText<HTMLVideoElement>('Video');
    at(video, 3, true);
    await userEvent.click(screen.getByRole('button', { name: 'Other' }));
    fireEvent.loadedMetadata(video);
    await Promise.resolve();
    expect(play).toHaveBeenCalledTimes(1);
  });
});
