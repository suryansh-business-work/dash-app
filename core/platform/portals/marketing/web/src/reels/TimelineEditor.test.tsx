import { renderPage } from '@dashapp/platform-ui/testing';
import { fireEvent, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { definition, member } from '../fixtures.ts';
import type { Timeline } from './api.ts';
import { clip, timeline, walk } from './fixtures.ts';
import { TimelineEditor } from './TimelineEditor.tsx';

function show(selected: string | null = null, t: Timeline = timeline(), time = 1000) {
  const on = { onSelect: vi.fn(), onSeek: vi.fn(), onLive: vi.fn(), onDragEnd: vi.fn(), onNudge: vi.fn() };
  renderPage(<TimelineEditor timeline={t} time={time} selected={selected} {...on} />, { definition, session: member });
  return on;
}
const block = (name: string) => screen.getByRole('button', { name: `Clip ${name}` });
const starts = (fn: ReturnType<typeof vi.fn>) => (fn.mock.calls.at(-1)![0] as Timeline).tracks.flatMap((t) => t.clips).map((c) => [c.id, c.start, c.duration, c.trim]);

describe('The timeline', () => {
  it('lays the tracks out with the time, and picks a clip or nothing', () => {
    const on = show('c1');
    expect(screen.getByText('0:01.0 / 0:07.0')).toBeInTheDocument();
    for (const name of ['Walk', 'Hello there', 'Song', 'door.png']) expect(block(name)).toBeInTheDocument();
    expect(block('Walk')).toHaveAttribute('aria-pressed', 'true');
    expect(block('Song')).toHaveAttribute('aria-pressed', 'false');
    fireEvent.click(block('Walk'));
    expect(on.onSelect).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText('Audio'));
    expect(on.onSelect).toHaveBeenLastCalledWith(null);
  });

  it('names a clip by what it has', () => {
    show(null, timeline({ tracks: [{ id: 't1', kind: 'video', name: 'Video', clips: [clip('c9', 'video')] }] }), 0);
    expect(block('c9')).toBeInTheDocument();
  });

  it('moves the playhead from the ruler and zooms', () => {
    const on = show();
    fireEvent.click(screen.getByRole('slider', { name: 'Playhead' }), { clientX: 500 });
    expect(on.onSeek).toHaveBeenLastCalledWith(5000);
    fireEvent.click(screen.getByRole('slider', { name: 'Playhead' }), { clientX: -50 });
    expect(on.onSeek).toHaveBeenLastCalledWith(0);
    fireEvent.change(screen.getByRole('slider', { name: 'Zoom' }), { target: { value: '0.2' } });
    fireEvent.click(screen.getByRole('slider', { name: 'Playhead' }), { clientX: 500 });
    expect(on.onSeek).toHaveBeenLastCalledWith(2500);
  });

  it('moves a clip by dragging it, and tells the studio where the drag began', () => {
    const t = timeline();
    const on = show(null, t);
    fireEvent.mouseDown(block('Hello there'), { clientX: 100 });
    expect(on.onSelect).toHaveBeenCalledWith('c2');
    fireEvent.mouseMove(window, { clientX: 150 });
    expect(starts(on.onLive).find(([id]) => id === 'c2')).toEqual(['c2', 1000, 2000, 0]);
    fireEvent.mouseUp(window);
    expect(on.onDragEnd).toHaveBeenCalledWith(t);
    fireEvent.mouseMove(window, { clientX: 400 });
    expect(on.onLive).toHaveBeenCalledTimes(1);
  });

  it('trims the start and the end', () => {
    const on = show();
    fireEvent.mouseDown(screen.getByRole('separator', { name: 'Trim start of Walk' }), { clientX: 0 });
    fireEvent.mouseMove(window, { clientX: 10 });
    expect(starts(on.onLive).find(([id]) => id === 'c1')).toEqual(['c1', 100, 3900, 100]);
    fireEvent.mouseUp(window);
    fireEvent.mouseDown(screen.getByRole('separator', { name: 'Trim end of Walk' }), { clientX: 0 });
    fireEvent.mouseMove(window, { clientX: -10 });
    expect(starts(on.onLive).find(([id]) => id === 'c1')).toEqual(['c1', 0, 3900, 0]);
    fireEvent.mouseUp(window);
    expect(on.onDragEnd).toHaveBeenCalledTimes(2);
  });

  it('moves with the arrow keys, ten times as far with shift, and picks with Enter', () => {
    const on = show();
    fireEvent.keyDown(block('Hello there'), { key: 'ArrowRight' });
    expect(starts(on.onNudge).find(([id]) => id === 'c2')![1]).toBe(600);
    fireEvent.keyDown(block('Hello there'), { key: 'ArrowLeft', shiftKey: true });
    expect(starts(on.onNudge).find(([id]) => id === 'c2')![1]).toBe(0);
    fireEvent.keyDown(block('Walk'), { key: 'Enter' });
    expect(on.onSelect).toHaveBeenLastCalledWith('c1');
    fireEvent.keyDown(block('Walk'), { key: 'x' });
    expect(on.onNudge).toHaveBeenCalledTimes(2);
    expect(walk.id).toBe('c1');
  });
});
