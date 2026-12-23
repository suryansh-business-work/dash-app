import { renderPage } from '@dashapp/platform-ui/testing';
import { render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { definition, member } from '../fixtures.ts';
import { clip, door, song, timeline, walk, words } from './fixtures.ts';
import { Preview } from './Preview.tsx';

const clocks = new WeakMap<object, number>();
const play = vi.fn(() => Promise.resolve());
const rejected = vi.fn(() => Promise.reject(new Error('blocked')));
const pause = vi.fn();
Object.defineProperty(HTMLMediaElement.prototype, 'currentTime', { configurable: true, get() { return clocks.get(this) ?? 0; }, set(v: number) { clocks.set(this, v); } });
Object.defineProperty(HTMLMediaElement.prototype, 'play', { configurable: true, get: () => play });
Object.defineProperty(HTMLMediaElement.prototype, 'pause', { configurable: true, get: () => pause });
afterEach(() => vi.clearAllMocks());

const show = (time: number, playing = false, t = timeline()) => renderPage(<Preview timeline={t} time={time} playing={playing} />, { definition, session: member });

describe('The preview', () => {
  it('draws what is on the screen at the playhead', () => {
    show(600);
    expect(screen.getByLabelText('Preview of the reel at 0.6 seconds')).toBeInTheDocument();
    expect(screen.getByText('Hello there')).toBeInTheDocument();
    expect(screen.getByLabelText('Video Walk')).toHaveAttribute('src', 'https://cdn.example/walk.mp4');
    expect(screen.getByLabelText('Sound Song')).toHaveProperty('muted', true);
    expect(screen.getByLabelText('Subtitle')).toHaveTextContent('First line');
    expect(pause).toHaveBeenCalled();
  });

  it('shows a picture, and says when nothing is there', () => {
    const { unmount } = show(4500);
    expect(document.querySelector('img')).toHaveAttribute('src', 'https://cdn.example/door.png');
    expect(screen.queryByText('Nothing here at this time')).toBeNull();
    unmount();
    show(60_000, false, timeline({ aspect: '16:9' }));
    expect(screen.getByText('Nothing here at this time')).toBeInTheDocument();
    expect(screen.queryByLabelText('Subtitle')).toBeNull();
  });

  it('plays media from where the playhead is, and copes with a player that refuses', () => {
    const t = timeline();
    const { rerender } = render(<Preview timeline={t} time={1000} playing />);
    const video = screen.getByLabelText('Video Walk') as HTMLVideoElement;
    expect(video.currentTime).toBe(1);
    expect(play).toHaveBeenCalled();
    // A little later: the player is near enough, so it is left alone.
    video.currentTime = 1.25;
    rerender(<Preview timeline={t} time={1300} playing />);
    expect(video.currentTime).toBe(1.25);
    // Much later: it is moved.
    rerender(<Preview timeline={t} time={2000} playing />);
    expect(video.currentTime).toBe(2);
    Object.defineProperty(HTMLMediaElement.prototype, 'play', { configurable: true, get: () => rejected });
    rerender(<Preview timeline={t} time={500} playing />);
    expect(rejected).toHaveBeenCalled();
    Object.defineProperty(HTMLMediaElement.prototype, 'play', { configurable: true, get: () => play });
  });

  it('copes with a clip without media', () => {
    const t = timeline({ tracks: [{ id: 't1', kind: 'video', name: 'Video', clips: [clip('c9', 'video', { label: 'Empty' }), clip('c8', 'image', { label: 'Blank' })] }], subtitles: [] });
    show(0, false, t);
    expect(screen.getByLabelText('Video Empty')).not.toHaveAttribute('src');
    expect(screen.getByAltText('Blank')).toBeInTheDocument();
    expect([song, walk, words, door].length).toBe(4);
  });
});
