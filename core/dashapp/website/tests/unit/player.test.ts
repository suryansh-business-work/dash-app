import { describe, expect, it } from 'vitest';
import { activeLine, cueText, formatTime, keyAction, nextDock, nextSpeed, percent, slideAt } from '../../src/scripts/player';

describe('player', () => {
  it('writes times as minutes and seconds', () => {
    expect(formatTime(0)).toBe('0:00');
    expect(formatTime(75.9)).toBe('1:15');
    expect(formatTime(148)).toBe('2:28');
    expect(formatTime(Number.NaN)).toBe('0:00');
    expect(formatTime(-3)).toBe('0:00');
  });

  it('maps keys to actions and leaves a focused control its own keys', () => {
    expect(keyAction(' ', false)).toBe('toggle');
    expect(keyAction('K', false)).toBe('toggle');
    expect(keyAction('ArrowLeft', false)).toBe('back');
    expect(keyAction('ArrowRight', false)).toBe('forward');
    expect(keyAction('m', true)).toBe('mute');
    expect(keyAction('c', false)).toBe('captions');
    expect(keyAction('f', false)).toBe('fullscreen');
    expect(keyAction('i', true)).toBe('mini');
    expect(keyAction('T', false)).toBe('transcript');
    expect(keyAction(' ', true)).toBeNull();
    expect(keyAction('ArrowRight', true)).toBeNull();
    expect(keyAction('ArrowLeft', true)).toBeNull();
    expect(keyAction('k', true)).toBe('toggle');
    expect(keyAction('x', false)).toBeNull();
  });

  it('floats a playing film that leaves the screen, until it comes back or is closed', () => {
    expect(nextDock('inline', 'out', true)).toBe('mini');
    expect(nextDock('inline', 'out', false)).toBe('inline');
    expect(nextDock('minimized', 'out', true)).toBe('minimized');
    expect(nextDock('mini', 'minimize', true)).toBe('minimized');
    expect(nextDock('minimized', 'minimize', false)).toBe('mini');
    expect(nextDock('inline', 'minimize', true)).toBe('inline');
    expect(nextDock('mini', 'in', true)).toBe('inline');
    expect(nextDock('minimized', 'close', false)).toBe('inline');
    expect(nextDock('inline', 'pin', false)).toBe('mini');
    expect(nextDock('mini', 'pin', true)).toBe('inline');
    expect(nextDock('minimized', 'pin', true)).toBe('inline');
  });

  it('finds the line being said', () => {
    expect(activeLine([0.5, 2.8, 7.5], 0)).toBe(-1);
    expect(activeLine([0.5, 2.8, 7.5], 2.76)).toBe(1);
    expect(activeLine([0.5, 2.8, 7.5], 60)).toBe(2);
    expect(activeLine([], 3)).toBe(-1);
  });

  it('goes round the slides', () => {
    expect(slideAt(0, 1, 2)).toBe(1);
    expect(slideAt(1, 1, 2)).toBe(0);
    expect(slideAt(0, -1, 2)).toBe(1);
  });

  it('cycles the speeds', () => {
    expect(nextSpeed(1)).toBe(1.25);
    expect(nextSpeed(2)).toBe(0.75);
    expect(nextSpeed(0.75)).toBe(1);
    expect(nextSpeed(3)).toBe(1);
  });

  it('places a time on the bar', () => {
    expect(percent(45, 90)).toBe(50);
    expect(percent(100, 90)).toBe(100);
    expect(percent(-1, 90)).toBe(0);
    expect(percent(5, Number.NaN)).toBe(0);
    expect(percent(5, 0)).toBe(0);
  });

  it('turns a cue into plain text', () => {
    expect(cueText('<v Narrator>Launch an\nidea.</v>')).toBe('Launch an idea.');
  });
});
