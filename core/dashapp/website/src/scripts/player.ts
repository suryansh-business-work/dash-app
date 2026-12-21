/** The pure part of the video player: time labels, keys and moving between slides. The DOM part is src/ui/player.ts. */

/** `75` is `1:15`. Anything that is not a time yet (no metadata) is `0:00`. */
export function formatTime(seconds: number): string {
  const whole = Number.isFinite(seconds) && seconds > 0 ? Math.floor(seconds) : 0;
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}

export type Action = 'toggle' | 'back' | 'forward' | 'mute' | 'captions' | 'fullscreen';

const KEYS: Record<string, Action> = {
  ' ': 'toggle', k: 'toggle', arrowleft: 'back', arrowright: 'forward', m: 'mute', c: 'captions', f: 'fullscreen',
};

/**
 * What a key does inside a player, if anything. A key pressed on a button or a slider keeps its own meaning
 * (Space presses the button, arrows move the slider).
 */
export function keyAction(key: string, onControl: boolean): Action | null {
  const action = KEYS[key.toLowerCase()] ?? null;
  if (onControl && (action === 'toggle' && key === ' ' || action === 'back' || action === 'forward')) return null;
  return action;
}

/** The slide `step` places from `index`, going round at both ends. */
export function slideAt(index: number, step: number, count: number): number {
  return (((index + step) % count) + count) % count;
}

export const SPEEDS = [1, 1.25, 1.5, 2, 0.75] as const;

export function nextSpeed(current: number): number {
  return SPEEDS[slideAt(SPEEDS.indexOf(current as (typeof SPEEDS)[number]), 1, SPEEDS.length)]!;
}

/** Where `seconds` of `duration` is, from 0 to 100. */
export function percent(seconds: number, duration: number): number {
  return Number.isFinite(duration) && duration > 0 ? Math.min(100, Math.max(0, (seconds / duration) * 100)) : 0;
}

/** A caption cue as plain text: WebVTT tags removed, lines joined. */
export function cueText(raw: string): string {
  // A tag holds no `<` either, so a cue full of them is still read in one pass.
  return raw.replaceAll(/<[^<>]*>/g, '').replaceAll(/\s+/g, ' ').trim();
}
