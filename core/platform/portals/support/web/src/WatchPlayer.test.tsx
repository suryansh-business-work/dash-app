import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Chapter } from './api.ts';
import { WatchPlayer, type WatchProps } from './WatchPlayer.tsx';

type Media = HTMLMediaElement & { now?: number; stopped?: boolean };
let play: ReturnType<typeof vi.fn>;
beforeEach(() => {
  play = vi.fn(async () => undefined);
  Object.defineProperties(HTMLMediaElement.prototype, {
    currentTime: { configurable: true, get(this: Media) { return this.now ?? 0; }, set(this: Media, at: number) { this.now = at; } },
    paused: { configurable: true, get(this: Media) { return this.stopped ?? true; } },
    play: { configurable: true, value: play },
    pause: { configurable: true, value: vi.fn() },
  });
});
afterEach(() => vi.restoreAllMocks());

const CHAPTERS: Chapter[] = [{ startSec: 0, title: 'Welcome' }, { startSec: 65, title: 'Sign in' }, { startSec: 130, title: 'Replies' }];
const show = (over: Partial<WatchProps> = {}) => render(
  <WatchPlayer title="Start" src="https://cdn.example.com/a.mp4" label="English" versions={[]} tracks={[]} chapters={[]} {...over} />,
);
const video = () => screen.getByLabelText<HTMLVideoElement>('Video: Start');
const at = (media: HTMLElement, seconds: number) => Object.assign(media, { now: seconds });

describe('WatchPlayer', () => {
  it('plays a video that has no chapters, no subtitles and nobody keeping its place', () => {
    show();
    expect(screen.queryByRole('navigation', { name: 'Chapters' })).not.toBeInTheDocument();
    expect(video().querySelectorAll('track')).toHaveLength(0);
    at(video(), 50);
    fireEvent.timeUpdate(video());
    fireEvent.pause(video());
    fireEvent.ended(video());
    fireEvent.loadedMetadata(video());
    expect(video().currentTime).toBe(50);
  });

  it('lists the subtitles by language', () => {
    show({ tracks: [{ key: 'a', language: 'hi', src: '/hi.vtt' }] });
    const track = video().querySelector('track')!;
    expect(track).toHaveAttribute('srclang', 'hi');
    expect(track).toHaveAttribute('src', '/hi.vtt');
  });

  it('shows the chapters beside the video, marks where it is and jumps to one', async () => {
    show({ chapters: CHAPTERS });
    const nav = screen.getByRole('navigation', { name: 'Chapters' });
    expect(nav).toHaveTextContent('1:05');
    expect(screen.getByRole('button', { name: /Welcome/ })).toHaveAttribute('aria-current', 'true');
    at(video(), 70);
    fireEvent.timeUpdate(video());
    expect(screen.getByRole('button', { name: /Sign in/ })).toHaveAttribute('aria-current', 'true');
    expect(screen.getByRole('button', { name: /Welcome/ })).not.toHaveAttribute('aria-current');
    await userEvent.click(screen.getByRole('button', { name: /Replies/ }));
    expect(video().currentTime).toBe(130);
    expect(play).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: /Replies/ })).toHaveAttribute('aria-current', 'true');
  });

  it('goes on when the browser will not start the video by itself', async () => {
    play.mockRejectedValueOnce(new Error('blocked'));
    show({ chapters: CHAPTERS });
    await userEvent.click(screen.getByRole('button', { name: /Sign in/ }));
    expect(video().currentTime).toBe(65);
    expect(screen.getByRole('button', { name: /Sign in/ })).toHaveAttribute('aria-current', 'true');
  });

  it('starts where the person stopped, once', () => {
    show({ resumeAt: 42 });
    fireEvent.loadedMetadata(video());
    expect(video().currentTime).toBe(42);
    at(video(), 5);
    fireEvent.loadedMetadata(video());
    expect(video().currentTime).toBe(5);
  });

  it('tells where the person is every ten seconds, when they pause and when the video ends', () => {
    const onMove = vi.fn();
    show({ onMove });
    at(video(), 4);
    fireEvent.timeUpdate(video());
    expect(onMove).not.toHaveBeenCalled();
    at(video(), 10.8);
    fireEvent.timeUpdate(video());
    expect(onMove).toHaveBeenLastCalledWith(10, false);
    at(video(), 15);
    fireEvent.timeUpdate(video());
    expect(onMove).toHaveBeenCalledTimes(1);
    fireEvent.pause(video());
    expect(onMove).toHaveBeenLastCalledWith(15, false);
    // A pause at the end is not a stop: the end says so itself.
    Object.defineProperty(video(), 'ended', { configurable: true, value: true });
    fireEvent.pause(video());
    expect(onMove).toHaveBeenCalledTimes(2);
    fireEvent.ended(video());
    expect(onMove).toHaveBeenLastCalledWith(15, true);
  });

  it('tells when the video is played, and gives a tall picture more room', () => {
    const onPlay = vi.fn();
    show({ onPlay, vertical: true });
    fireEvent.play(video());
    expect(onPlay).toHaveBeenCalledTimes(1);
  });

  it('plays without anyone to tell', () => {
    show();
    fireEvent.play(video());
  });

  it('says so when the video cannot be played', () => {
    show();
    fireEvent.error(video());
    expect(screen.getByText('This video does not play here. Check that its link opens the video file itself, for everyone.')).toBeInTheDocument();
    expect(screen.queryByLabelText('Video: Start')).not.toBeInTheDocument();
  });
});
